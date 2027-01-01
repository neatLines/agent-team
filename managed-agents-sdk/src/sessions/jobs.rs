use super::*;
use crate::Control;
use std::time::Duration;
pub(crate) fn init(conn: &Connection) -> rusqlite::Result<()> {
    // Keep the existing session exclusion and startup recovery checks on message_results.
    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS durable_jobs(
            run INTEGER PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
            claimed INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS durable_ready ON durable_jobs(claimed,run);
        CREATE TABLE IF NOT EXISTS run_controls(
            run INTEGER PRIMARY KEY REFERENCES runs(id) ON DELETE CASCADE,
            phase TEXT NOT NULL DEFAULT 'pending'
        );
        CREATE TRIGGER IF NOT EXISTS track_live AFTER INSERT ON live BEGIN
            INSERT INTO run_controls(run) VALUES(NEW.run);
        END;",
    )
}

impl Client {
    pub(super) async fn submit(&self, session: i64, input: &RunInput) -> SdkResult<i64> {
        let (id, worker) = runtime::start(self.db.clone(), session, input, Box::new(|_| None))?;
        drop(worker);
        Ok(id)
    }
    pub(super) async fn pause(&self, id: i64) -> SdkResult<()> {
        transition(&self.db, id, "pending", "pausing")
    }
    pub(super) async fn resume(&self, id: i64) -> SdkResult<()> {
        transition(&self.db, id, "paused", "resuming")
    }
}
fn transition(db: &Db, id: i64, from: &str, to: &str) -> SdkResult<()> {
    if !cfg!(target_os = "linux") {
        return Err(Error::Unsupported);
    }
    let conn = db.lock().map_err(|_| ERR)?;
    let changed = conn
        .execute(
            "UPDATE run_controls SET phase=CASE
            WHEN EXISTS(SELECT 1 FROM durable_jobs WHERE run=?1 AND claimed=0)
            THEN CASE ?3 WHEN 'pausing' THEN 'paused' WHEN 'resuming' THEN 'pending' ELSE ?3 END
            ELSE ?3 END
        WHERE run=?1 AND phase=?2
        AND EXISTS(SELECT 1 FROM message_results WHERE run=?1 AND state='pending')",
            params![id, from, to],
        )
        .map_err(|_| ERR)?;
    if changed == 1 {
        Ok(())
    } else {
        Err(Error::Conflict)
    }
}
pub(crate) fn finish(db: &Db, id: i64) {
    if let Ok(conn) = db.lock() {
        let _ = conn.execute(
            "UPDATE run_controls SET phase='finishing' WHERE run=? AND phase!='timed_out'",
            [id],
        );
    }
}

pub fn control(db: &Db, id: i64, elapsed: Duration, limit: Option<u64>) -> Control {
    let Ok(conn) = db.lock() else {
        return Control::Stop;
    };
    let Ok(phase) = conn.query_row(
        "SELECT c.phase FROM message_results p JOIN run_controls c ON p.run=c.run
         WHERE p.run=? AND p.state='pending'",
        [id],
        |row| row.get::<_, String>(0),
    ) else {
        return Control::Stop;
    };
    if limit.is_some_and(|seconds| elapsed.as_secs() >= seconds) {
        let _ = conn.execute(
            "UPDATE run_controls SET phase='timed_out' WHERE run=?",
            [id],
        );
        return Control::Stop;
    }
    match phase.as_str() {
        "pausing" | "paused" => Control::Pause,
        _ => Control::Run,
    }
}
pub fn acknowledge(db: &Db, id: i64, paused: bool) {
    let (from, to) = if paused {
        ("pausing", "paused")
    } else {
        ("resuming", "pending")
    };
    let _ = transition(db, id, from, to);
}
#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Db {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        init(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO agents(id) VALUES('writer');
        INSERT INTO sessions(id,request,agent) VALUES(1,'s','writer');
        INSERT INTO runs(id,sid,request,message) VALUES(1,1,'first','test');
        INSERT INTO message_results(run,state) VALUES(1,'pending');
        INSERT INTO live(run,tools) VALUES(1,'[{\"name\":\"read\"}]');",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO run_context VALUES(1,?)",
            [serde_json::to_string(&crate::sessions::RunContext::default()).unwrap()],
        )
        .unwrap();
        Arc::new(Database {
            conn: Mutex::new(conn),
            _owner: None,
            runtime: RuntimeConfig::default(),
        })
    }

    #[tokio::test]
    async fn api_replays_job_and_rejects_mutated_retry() {
        let db = fixture();
        let client = Client { db: db.clone() };
        let mut req = RunInput {
            message: "test".into(),
            context: Default::default(),
            request_id: "first".into(),
        };
        let id = client.submit(1, &req).await.unwrap();
        let record = client.run_status(id).await.unwrap();
        assert_eq!(record.session, 1);
        assert_eq!(record.tools[0]["name"], "read");
        req.message = "changed".into();
        assert_eq!(client.submit(1, &req).await.unwrap_err(), Error::Conflict);
        assert_eq!(client.run_status(1).await.unwrap().status, "pending");
        assert_eq!(client.run_status(99).await.unwrap_err(), Error::NotFound);
        db.lock()
            .unwrap()
            .execute("UPDATE message_results SET state='done'", [])
            .unwrap();
        assert_eq!(client.pause(1).await.unwrap_err(), Error::Conflict);
    }

    #[test]
    fn only_explicit_deadlines_stop_execution() {
        let db = fixture();
        let mut settings = RuntimeConfig::default();
        let mut profile = Profile::default();
        let unlimited = settings.execution_limit(&profile);
        assert_eq!(unlimited, None);
        assert_eq!(
            control(&db, 1, Duration::from_secs(100000), unlimited),
            Control::Run
        );
        settings.timeout_seconds = Some(3600);
        let hour = settings.execution_limit(&profile);
        assert_eq!(hour, Some(3600));
        assert_eq!(
            control(&db, 1, Duration::from_secs(601), hour),
            Control::Run
        );
        profile.timeout_seconds = Some(5400);
        assert_eq!(settings.execution_limit(&profile), hour);
        profile.timeout_seconds = Some(1200);
        assert_eq!(settings.execution_limit(&profile), Some(1200));
        settings.timeout_seconds = None;
        assert_eq!(settings.execution_limit(&profile), Some(1200));
        assert_eq!(
            control(&db, 1, Duration::from_secs(3600), hour),
            Control::Stop
        );
        let phase: String = db
            .lock()
            .unwrap()
            .query_row("SELECT phase FROM run_controls WHERE run=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(phase, "timed_out");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn controls_acknowledge_guest_and_expire() {
        let db = fixture();
        let tick = || control(&db, 1, Duration::from_secs(7200), None);
        transition(&db, 1, "pending", "pausing").unwrap();
        assert_eq!(tick(), Control::Pause);
        acknowledge(&db, 1, true);
        transition(&db, 1, "paused", "resuming").unwrap();
        assert_eq!(tick(), Control::Run);
        acknowledge(&db, 1, false);
        assert_eq!(
            control(&db, 1, Duration::from_secs(61), Some(60)),
            Control::Stop
        );
    }
}
#[cfg(test)]
mod session_api {
    use super::*;

    #[tokio::test]
    async fn controls_target_current_session_without_a_sequence() {
        let client = Client::in_memory().unwrap();
        client
            .db
            .lock()
            .unwrap()
            .execute_batch(
                "
        INSERT INTO agents(id) VALUES('writer');
        INSERT INTO sessions(id,request,agent) VALUES(17,'s','writer');
        INSERT INTO runs(id,sid,request,message) VALUES(81,17,'msg','hello');
        INSERT INTO message_results(run,state) VALUES(81,'pending');
        INSERT INTO live(run) VALUES(81);",
            )
            .unwrap();
        let session = client.get_session(17).unwrap();

        assert_eq!(client.get_session(999).unwrap_err(), Error::NotFound);
        let row = client.activity(100).await.unwrap().pop().unwrap();
        assert_eq!(row.session, 17);
        assert!(serde_json::to_value(row).unwrap().get("id").is_none());
        assert_eq!(session.interrupt("previous").await, Err(Error::NotFound));
        session.interrupt("msg").await.unwrap();
        assert_eq!(client.activity(100).await.unwrap()[0].status, "cancelling");
    }

    #[tokio::test]
    async fn session_settings_survive_reopen() {
        let client = Client::in_memory().unwrap();
        client.register(&Agent { id: "a".into() }).await.unwrap();
        let spec = SessionInput {
            agent_id: "a".into(),
            request_id: "thread".into(),
        };
        let s = client.session(&spec).await.unwrap();
        s.configure(&SessionConfig {
            instructions: "guide".into(),
            ..Default::default()
        })
        .await
        .unwrap();
        let next = client
            .session(&spec)
            .await
            .unwrap()
            .input(&Message::new("two", "next"))
            .unwrap();

        assert_eq!(next.context.instructions, "guide");
    }
}
