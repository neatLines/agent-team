use super::*;
use std::time::Duration;
use tokio::sync::mpsc;
pub(crate) fn activity(
    db: &Connection,
    id: Option<i64>,
    limit: usize,
) -> Result<Vec<Activity>, Error> {
    let mut stmt = db
        .prepare(
            "SELECT r.request,
            CASE
                WHEN p.state='pending' AND c.phase IN ('pausing','paused','resuming') THEN c.phase
                WHEN p.state='pending' AND d.claimed=0 THEN 'queued'
                ELSE p.state
            END,
            l.text,l.model,l.input,l.output,
            coalesce(l.elapsed,cast((julianday('now')-l.started)*86400000 as integer)),
            s.agent,s.id,cast((l.started-2440587.5)*86400 as integer),l.tools,json_extract(p.result,'$.reason')
         FROM live l
         LEFT JOIN durable_jobs d ON d.run=l.run
         LEFT JOIN run_controls c ON l.run=c.run
         JOIN runs r ON r.id=l.run
         JOIN sessions s ON s.id=r.sid
         JOIN message_results p ON p.run=l.run
         WHERE ?1 IS NULL OR r.id=?1
         ORDER BY r.id DESC LIMIT ?2",
        )
        .map_err(|_| ERR)?;
    stmt.query_map(
        params![id, i64::try_from(limit).map_err(|_| Error::Invalid)?],
        |r| {
            Ok(Activity {
                status: r.get(1)?,
                reason: r.get(11)?,
                text: r.get(2)?,
                model: r.get(3)?,
                input: r.get(4)?,
                output: r.get(5)?,
                elapsed_ms: r.get(6)?,
                agent: r.get(7)?,
                session: r.get(8)?,
                request: r.get(0)?,
                started: r.get(9)?,
                tools: serde_json::from_str(&r.get::<_, String>(10)?)
                    .map_err(|_| rusqlite::Error::InvalidQuery)?,
            })
        },
    )
    .map_err(|_| ERR)?
    .collect::<rusqlite::Result<Vec<_>>>()
    .map_err(|_| ERR)
}
pub(super) fn idle(db: &Connection, id: i64) -> Result<Agent, Error> {
    let name: String = db
        .query_row("SELECT agent FROM sessions WHERE id=?", [id], |r| r.get(0))
        .optional()
        .map_err(|_| ERR)?
        .ok_or(Error::NotFound)?;
    let busy:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM runs r JOIN message_results p ON r.id=p.run WHERE sid=? AND state IN ('pending','cancelling'))",[id],|r|r.get(0)).map_err(|_|ERR)?;
    if busy {
        return Err(Error::Conflict);
    }
    if db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM archives WHERE sid=?)",
            [id],
            |row| row.get::<_, bool>(0),
        )
        .map_err(|_| ERR)?
    {
        return Err(Error::Conflict);
    }
    agent(db, &name)
}

impl Client {
    pub async fn activity(&self, limit: usize) -> SdkResult<Vec<Activity>> {
        let conn = self.db.lock().map_err(|_| ERR)?;
        activity(&conn, None, limit)
    }
    pub(super) async fn run_status(&self, id: i64) -> SdkResult<Activity> {
        let conn = self.db.lock().map_err(|_| ERR)?;
        activity(&conn, Some(id), 1)?.pop().ok_or(Error::NotFound)
    }
    /// Receive snapshots until the run ends, the session is deleted or the receiver is dropped.
    pub(super) async fn watch(&self, id: i64) -> SdkResult<mpsc::Receiver<Activity>> {
        let mut row = self.run_status(id).await?;
        let (tx, rx) = mpsc::channel(8);
        let sdk = self.clone();
        tokio::spawn(async move {
            loop {
                let done = !matches!(
                    row.status.as_str(),
                    "queued" | "pending" | "cancelling" | "paused" | "pausing" | "resuming"
                );
                if tx.send(row).await.is_err() || done {
                    break;
                }
                tokio::select! {
                _=tx.closed()=>break,
                _=tokio::time::sleep(Duration::from_millis(180))=>{}
                }
                let Ok(next) = sdk.run_status(id).await else {
                    break;
                };
                row = next;
            }
        });
        Ok(rx)
    }
    pub(super) async fn cancel(&self, id: i64) -> SdkResult<()> {
        let mut conn = self.db.lock().map_err(|_| ERR)?;
        let tx = conn.transaction().map_err(|_| ERR)?;
        let changed=tx.execute("UPDATE message_results SET state='cancelled' WHERE run=?1 AND state='pending' AND EXISTS(SELECT 1 FROM durable_jobs WHERE run=?1 AND claimed=0)",[id]).map_err(|_|ERR)?;
        if changed == 1 {
            tx.execute("UPDATE live SET elapsed=cast((julianday('now')-started)*86400000 as integer) WHERE run=?",[id]).map_err(|_|ERR)?;
        } else if tx
            .execute(
                "UPDATE message_results SET state='cancelling' WHERE run=? AND state='pending'",
                [id],
            )
            .map_err(|_| ERR)?
            == 0
        {
            return Err(Error::Conflict);
        }
        tx.commit().map_err(|_| ERR)
    }

    /// Mark the session inactive before releasing its ADX lease. If cleanup fails,
    /// replaying archive is safe and keeps the session closed to new runs.
    pub async fn archive(&self, id: i64) -> SdkResult<()> {
        let key = {
            let c = self.db.lock().map_err(|_| ERR)?;
            if !c
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM archives WHERE sid=?)",
                    [id],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(|_| ERR)?
            {
                idle(&c, id)?;
            }
            c.execute("INSERT OR IGNORE INTO archives VALUES(?)", [id])
                .map_err(|_| ERR)?;
            env_key(&c, id)?
        };
        let root = self.db.runtime.bindings.clone();
        tokio::task::spawn_blocking(move || {
            lease::release(&root, &key).map_err(|_| Error::Environment)
        })
        .await
        .map_err(|_| ERR)?
    }

    pub async fn delete_session(&self, id: i64) -> SdkResult<()> {
        self.archive(id).await?;

        let mut c = self.db.lock().map_err(|_| ERR)?;
        let tx = c.transaction().map_err(|_| ERR)?;

        for table in ["run_context", "live", "message_results"] {
            tx.execute(
                &format!("DELETE FROM {table} WHERE run IN (SELECT id FROM runs WHERE sid=?)"),
                [id],
            )
            .map_err(|_| ERR)?;
        }
        for table in ["checkpoints", "archives", "runs"] {
            tx.execute(&format!("DELETE FROM {table} WHERE sid=?"), [id])
                .map_err(|_| ERR)?;
        }
        tx.execute("DELETE FROM sessions WHERE id=?", [id])
            .map_err(|_| ERR)?;
        tx.commit().map_err(|_| ERR)?;
        Ok(())
    }
}
