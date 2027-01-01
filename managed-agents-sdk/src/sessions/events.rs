use super::*;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Created,
    ProfileChanged,
    Configured,
    ContextReset,
    Message,
    EnvironmentReady,
    Capabilities,
    ContextCreated,
    ContextResumed,
    RecoveryRequired,
    PromptSent,
    Report,
    Tool,
    Steering,
    Accepted,
    Deferred,
    Pausing,
    Paused,
    Resuming,
    Resumed,
    InterruptRequested,
    Completed,
    Cancelled,
    TimedOut,
    Failed,
    Unknown,
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Event {
    pub id: i64,
    pub session_id: i64,
    pub request_id: Option<String>,
    pub at_ms: i64,
    pub kind: EventKind,
    pub data: Value,
}

// Journal changes that must commit together with the corresponding state.
// No auth headers, raw transport errors or replayed ACP history enter this table.
pub(super) const SCHEMA: &str = r#"
 CREATE TABLE IF NOT EXISTS session_profiles(
 sid INTEGER PRIMARY KEY REFERENCES sessions(id) ON DELETE CASCADE, body TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS session_events(
 id INTEGER PRIMARY KEY AUTOINCREMENT, sid INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 request TEXT, at_ms INTEGER NOT NULL DEFAULT(CAST((julianday('now')-2440587.5)*86400000 AS INTEGER)),
 kind TEXT NOT NULL, data TEXT NOT NULL DEFAULT '{}');
 CREATE INDEX IF NOT EXISTS session_events_cursor ON session_events(sid,id);
 CREATE INDEX IF NOT EXISTS run_events_cursor ON session_events(sid,request,id);
 CREATE TRIGGER IF NOT EXISTS session_created AFTER INSERT ON sessions BEGIN
   INSERT INTO session_profiles SELECT NEW.id,coalesce((SELECT body FROM profiles WHERE agent=NEW.agent),'{}');
   INSERT INTO session_events(sid,kind) VALUES(NEW.id,'created');
 END;
 CREATE TRIGGER IF NOT EXISTS session_closed AFTER INSERT ON archives BEGIN
   INSERT INTO session_events(sid,kind) VALUES(NEW.sid,'closed');
 END;
 CREATE TRIGGER IF NOT EXISTS input_accepted AFTER INSERT ON runs BEGIN
   INSERT INTO session_events(sid,request,kind,data) VALUES(NEW.sid,NEW.request,'message',json_object('text',NEW.message));
 END;
 CREATE TRIGGER IF NOT EXISTS result_changed AFTER UPDATE OF state ON message_results
 WHEN NEW.state<>OLD.state BEGIN
   INSERT INTO session_events(sid,request,kind,data)
   SELECT sid,request,CASE NEW.state WHEN 'done' THEN 'completed' WHEN 'cancelling' THEN 'interrupt_requested'
      ELSE NEW.state END,coalesce(NEW.result,'{}') FROM runs WHERE id=NEW.run;
 END;
 CREATE TRIGGER IF NOT EXISTS control_changed AFTER UPDATE OF phase ON run_controls
 WHEN OLD.phase<>NEW.phase AND NEW.phase IN ('pausing','paused','resuming','pending') BEGIN
   INSERT INTO session_events(sid,request,kind)
   SELECT sid,request,CASE NEW.phase WHEN 'pending' THEN 'resumed' ELSE NEW.phase END FROM runs WHERE id=NEW.run;
 END;
"#;

pub(super) fn record(
    c: &Connection,
    sid: i64,
    request: Option<&str>,
    kind: EventKind,
    data: Value,
) -> SdkResult<()> {
    let name = serde_json::to_value(kind).map_err(|_| ERR)?;
    c.execute(
        "INSERT INTO session_events(sid,request,kind,data) VALUES(?,?,?,?)",
        params![sid, request, name.as_str().ok_or(ERR)?, data.to_string()],
    )
    .map_err(|_| ERR)?;
    Ok(())
}

pub(super) fn snapshot(c: &Connection, id: i64) -> SdkResult<Profile> {
    let body: String = c
        .query_row("SELECT body FROM session_profiles WHERE sid=?", [id], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|_| ERR)?
        .ok_or(Error::NotFound)?;
    serde_json::from_str(&body).map_err(|_| ERR)
}

impl Session {
    pub fn profile(&self) -> SdkResult<Profile> {
        let c = self.client.db.lock().map_err(|_| ERR)?;
        snapshot(&c, self.id)
    }

    /// Adopt the current definition while idle. A different adapter needs an explicit reset.
    pub async fn refresh_profile(&self) -> SdkResult<()> {
        let mut c = self.client.db.lock().map_err(|_| ERR)?;
        let tx = c.transaction().map_err(|_| ERR)?;
        let a = live::idle(&tx, self.id)?;
        let new = profiles::get_profile(&tx, &a.id)?;
        let old = snapshot(&tx, self.id)?;
        if old == new {
            return Ok(());
        }
        if new.adapter_id() != old.adapter_id()
            && tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM checkpoints WHERE sid=?)",
                    [self.id],
                    |row| row.get::<_, bool>(0),
                )
                .map_err(|_| ERR)?
        {
            record(
                &tx,
                self.id,
                None,
                EventKind::RecoveryRequired,
                json!({"reason":"adapter_changed"}),
            )?;
            tx.commit().map_err(|_| ERR)?;
            return Err(Error::RecoveryRequired);
        }
        tx.execute(
            "UPDATE session_profiles SET body=? WHERE sid=?",
            params![serde_json::to_string(&new).map_err(|_| ERR)?, self.id],
        )
        .map_err(|_| ERR)?;
        record(
            &tx,
            self.id,
            None,
            EventKind::ProfileChanged,
            json!({"adapter":new.adapter,"model":new.model,"reasoning_effort":new.reasoning_effort}),
        )?;
        tx.commit().map_err(|_| ERR)
    }

    /// Start a fresh native conversation on the next input. Never replay previous commands.
    pub fn reset_context(&self) -> SdkResult<()> {
        let mut c = self.client.db.lock().map_err(|_| ERR)?;
        let tx = c.transaction().map_err(|_| ERR)?;
        live::idle(&tx, self.id)?;
        tx.execute("DELETE FROM checkpoints WHERE sid=?", [self.id])
            .map_err(|_| ERR)?;
        record(&tx, self.id, None, EventKind::ContextReset, json!({}))?;
        tx.commit().map_err(|_| ERR)
    }

    pub async fn events(&self) -> SdkResult<Vec<Event>> {
        self.events_after(None).await
    }
    /// A page of up to 100 durable events strictly after the supplied cursor.
    pub async fn events_after(&self, after: Option<i64>) -> SdkResult<Vec<Event>> {
        self.event_page(after, None)
    }
    pub(super) fn event_page(
        &self,
        after: Option<i64>,
        request: Option<&str>,
    ) -> SdkResult<Vec<Event>> {
        let c = self.client.db.lock().map_err(|_| ERR)?;
        let sql = if request.is_some() {
            "SELECT id,request,at_ms,kind,data FROM session_events
             WHERE sid=?1 AND id>?2 AND request=?3 ORDER BY id LIMIT 100"
        } else {
            "SELECT id,request,at_ms,kind,data FROM session_events
             WHERE sid=?1 AND id>?2 ORDER BY id LIMIT 100"
        };
        let mut query = c.prepare_cached(sql).map_err(|_| ERR)?;
        let cursor = after.unwrap_or_default();
        let mut rows = match request {
            Some(id) => query.query(params![self.id, cursor, id]),
            None => query.query(params![self.id, cursor]),
        }
        .map_err(|_| ERR)?;
        let mut out = vec![];
        while let Some(row) = rows.next().map_err(|_| ERR)? {
            let name: String = row.get(3).map_err(|_| ERR)?;
            let data: String = row.get(4).map_err(|_| ERR)?;
            out.push(Event {
                id: row.get(0).map_err(|_| ERR)?,
                session_id: self.id,
                request_id: row.get(1).map_err(|_| ERR)?,
                at_ms: row.get(2).map_err(|_| ERR)?,
                kind: serde_json::from_value(Value::String(name)).map_err(|_| ERR)?,
                data: serde_json::from_str(&data).map_err(|_| ERR)?,
            });
        }
        Ok(out)
    }

    /// Catch up and follow the same durable cursor, including after a client reconnect.
    pub fn subscribe(&self, mut after: Option<i64>) -> SdkResult<mpsc::Receiver<SdkResult<Event>>> {
        let (tx, rx) = mpsc::channel(32);
        let s = self.clone();
        let handle = tokio::runtime::Handle::try_current().map_err(|_| Error::Unavailable)?;
        handle.spawn(async move {
            loop {
                let page = match s.events_after(after).await {
                    Ok(page) => page,
                    Err(e) => {
                        let _ = tx.send(Err(e)).await;
                        return;
                    }
                };
                if page.is_empty() {
                    match s.caught_up_and_closed(after) {
                        Ok(true) => return,
                        Err(e) => {
                            let _ = tx.send(Err(e)).await;
                            return;
                        }
                        Ok(false) => {}
                    }
                    tokio::select! {
                        _ = tx.closed() => return,
                        _ = tokio::time::sleep(Duration::from_millis(180)) => {}
                    }
                }
                for event in page {
                    after = Some(event.id);
                    let closed = event.kind == EventKind::Closed;
                    if tx.send(Ok(event)).await.is_err() || closed {
                        return;
                    }
                }
            }
        });
        Ok(rx)
    }

    // Recheck the cursor with archive status since close may race an empty read.
    fn caught_up_and_closed(&self, after: Option<i64>) -> SdkResult<bool> {
        let c = self.client.db.lock().map_err(|_| ERR)?;
        c.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM sessions WHERE id=?1)
                OR (EXISTS(SELECT 1 FROM archives WHERE sid=?1)
                AND NOT EXISTS(SELECT 1 FROM session_events WHERE sid=?1 AND id>?2))",
            params![self.id, after.unwrap_or_default()],
            |row| row.get(0),
        )
        .map_err(|_| ERR)
    }
}
