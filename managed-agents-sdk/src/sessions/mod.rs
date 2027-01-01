//! Persistent agents, sessions, execution controls and ADX environment bindings.
use std::{collections::BTreeMap, path::PathBuf};

/// Execution settings provided once by the host application.
/// Use a dedicated binding directory per session database.
#[derive(Clone, Debug)]
pub struct RuntimeConfig {
    pub capacity: crate::Capacity,
    pub images: BTreeMap<String, String>,
    pub bindings: PathBuf,
    /// ADX-accessible host root. Defaults to the native subdirectory of bindings.
    pub native_root: Option<PathBuf>,
    pub permission: crate::PermissionPolicy,
    pub idle_seconds: u64,
    pub pause_ttl_seconds: u64,
    /// Optional wall-clock cap. Without a profile or runtime cap, execution is unlimited.
    pub timeout_seconds: Option<u64>,
    pub proxy: Option<String>,
}
impl RuntimeConfig {
    fn execution_limit(&self, profile: &Profile) -> Option<u64> {
        self.timeout_seconds
            .into_iter()
            .chain(profile.timeout_seconds)
            .min()
    }
}
impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            capacity: crate::Capacity::default(),
            images: BTreeMap::new(),
            bindings: ".agent-env".into(),
            native_root: None,
            permission: Default::default(),
            idle_seconds: 180,
            pause_ttl_seconds: 86400,
            timeout_seconds: None,
            proxy: None,
        }
    }
}
mod run;
pub use run::Run;
mod batch;
pub use batch::{Batch, BatchCancel, BatchHandle};
mod artifact;
pub use artifact::Artifacts;
mod worker;
pub use worker::RunWorker;
mod events;
pub use events::{Event, EventKind};
mod lease;
pub use lease::release_all;
mod live;
mod native;
mod profiles;
mod runtime;
pub use crate::acp::adapters::{
    Capabilities, Support, adapters, capabilities, config_mount, reasoning_efforts,
};
pub use profiles::Profile;
mod plan;
pub use crate::acp::{StopReason, Usage};
pub use plan::*;
pub fn valid_model(m: &str) -> bool {
    m.len() <= 192
        && !m.starts_with("-")
        && m.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-/:@+".contains(&b))
}
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    fs::File,
    path::Path,
    sync::{Arc, Mutex},
};
mod jobs;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Agent {
    pub id: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionInput {
    pub request_id: String,
    pub agent_id: String,
}
mod session;
pub use session::{CommandOutput, EnvironmentHandle, Message, Receipt, Session, SessionConfig};
#[derive(Clone, Debug, Serialize, Deserialize)]
struct RunInput {
    #[serde(default)]
    pub context: RunContext,
    pub request_id: String,
    pub message: String,
}
pub use crate::{Mount, WorkspaceSpec};
type RunContext = SessionConfig;
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct ModelOutput {
    #[serde(default)]
    pub usage: Usage,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub stop_reason: StopReason,
    pub answer: String,
    pub model: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct MessageResult {
    pub session_id: i64,
    pub request_id: String,
    pub message: String,
    pub output: ModelOutput,
}
#[derive(Debug, Serialize, Deserialize, Default)]
pub struct Activity {
    #[serde(default)]
    pub tools: Vec<serde_json::Value>,
    pub status: String,
    pub reason: Option<String>,
    pub text: String,
    pub model: String,
    pub input: i64,
    pub output: i64,
    pub elapsed_ms: i64,
    pub agent: String,
    pub session: i64,
    pub request: String,
    pub started: i64,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Error {
    Invalid,
    Configuration(ConfigIssue),
    Environment,
    Stopped(StopReason),
    Conflict,
    NotFound,
    Forbidden,
    Unsupported,
    Harness,
    /// Native turn ended on a model connection failure. Tools may already have run.
    ModelTransport,
    Cancelled,
    TimedOut,
    Unknown,
    RecoveryRequired,
    Unavailable,
    Internal,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Configuration(issue) => return write!(f, "invalid configuration ({issue:?})"),
            Self::Environment => "ADX environment preparation failed",
            Self::Stopped(reason) => return write!(f, "harness stopped ({reason:?})"),
            Self::Invalid => "invalid input",
            Self::Conflict => "conflicting request",
            Self::NotFound => "not found",
            Self::Forbidden => "operation not permitted",
            Self::Unsupported => "unsupported operation",
            Self::RecoveryRequired => "native context recovery requires attention",
            Self::Cancelled => "cancelled",
            Self::TimedOut => "execution timed out",
            Self::Unknown => "execution outcome unknown",
            Self::Harness => "adapter failed",
            Self::ModelTransport => "model connection interrupted",
            Self::Unavailable => "execution unavailable",
            Self::Internal => "internal session failure",
        })
    }
}
impl std::error::Error for Error {}
pub type SdkResult<T> = Result<T, Error>;

type Db = Arc<Database>;
struct Database {
    runtime: RuntimeConfig,
    conn: Mutex<Connection>,
    // Retain the process lock until all background tasks release the database.
    _owner: Option<File>,
}
impl Database {
    fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn.lock()
    }
}
#[derive(Clone)]
pub struct Client {
    db: Db,
}
const ERR: Error = Error::Internal;
const SCHEMA:&str="PRAGMA foreign_keys=ON;
 CREATE TABLE IF NOT EXISTS agents(id TEXT PRIMARY KEY NOT NULL);
 CREATE TABLE IF NOT EXISTS sessions(id INTEGER PRIMARY KEY AUTOINCREMENT, request TEXT UNIQUE NOT NULL,agent TEXT NOT NULL REFERENCES agents(id),config TEXT NOT NULL DEFAULT '{}',env_key TEXT NOT NULL UNIQUE DEFAULT(lower(hex(randomblob(16)))));
 CREATE TABLE IF NOT EXISTS runs(id INTEGER PRIMARY KEY AUTOINCREMENT,sid INTEGER REFERENCES sessions(id),request TEXT,message TEXT,UNIQUE(sid,request));
 CREATE TABLE IF NOT EXISTS live(run INTEGER PRIMARY KEY REFERENCES runs(id),started REAL DEFAULT (julianday('now')),elapsed INTEGER,text TEXT DEFAULT '',model TEXT DEFAULT '',input INTEGER DEFAULT 0,output INTEGER DEFAULT 0,tools TEXT DEFAULT '[]');
 CREATE TABLE IF NOT EXISTS profiles(agent TEXT PRIMARY KEY REFERENCES agents(id),body TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS archives(sid INTEGER PRIMARY KEY REFERENCES sessions(id));
 CREATE TABLE IF NOT EXISTS run_context(run INTEGER PRIMARY KEY REFERENCES runs(id),body TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS checkpoints(sid INTEGER PRIMARY KEY REFERENCES sessions(id),body TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS message_results(run INTEGER PRIMARY KEY REFERENCES runs(id),state TEXT NOT NULL,result TEXT);";
fn init(conn: &mut Connection, worker: bool) -> rusqlite::Result<()> {
    conn.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
    conn.execute_batch(SCHEMA)?;

    jobs::init(conn)?;
    conn.execute_batch(events::SCHEMA)?;
    conn.execute("INSERT OR IGNORE INTO session_profiles SELECT s.id,coalesce(p.body,'{}') FROM sessions s LEFT JOIN profiles p ON p.agent=s.agent",[])?;
    let tx = conn.transaction()?;
    // App and worker own disjoint sets of executions. Only reconcile our own lost owner.
    let scope = if worker {
        "run IN (SELECT run FROM durable_jobs WHERE claimed=1)"
    } else {
        "run NOT IN (SELECT run FROM durable_jobs)"
    };
    tx.execute(&format!("UPDATE live SET elapsed=cast((julianday('now')-started)*86400000 as integer) WHERE elapsed IS NULL AND {scope}"),[])?;
    tx.execute(&format!("UPDATE message_results SET state='unknown', result=json_object('reason',?) WHERE state IN ('pending','cancelling') AND {scope}"),
        [if worker {"worker_restarted"} else {"owner_restarted"}])?;
    tx.commit()?;
    Ok(())
}
fn agent(conn: &Connection, id: &str) -> Result<Agent, Error> {
    conn.query_row("SELECT id FROM agents WHERE id=?", [id], |r| {
        Ok(Agent { id: r.get(0)? })
    })
    .optional()
    .map_err(|_| ERR)?
    .ok_or(Error::NotFound)
}

impl Client {
    /// Open a persistent database. A second owner fails before any recovery writes.
    pub fn open(path: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::open_with_config(path, RuntimeConfig::default())
    }
    /// Open an exclusive session store with the application's runtime configuration.
    pub fn open_with_config(
        path: impl AsRef<Path>,
        runtime: RuntimeConfig,
    ) -> std::io::Result<Self> {
        if runtime.timeout_seconds == Some(0) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "timeout_seconds must be positive when set",
            ));
        }
        let path = path.as_ref();
        let lock = File::options()
            .create(true)
            .append(true)
            .open(path.with_added_extension("lock"))?;
        lock.try_lock().map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "session database already in use",
            )
        })?;
        let conn = Connection::open(path).map_err(std::io::Error::other)?;
        Self::from_connection(conn, Some(lock), runtime).map_err(std::io::Error::other)
    }
    pub fn in_memory() -> rusqlite::Result<Self> {
        Self::from_connection(
            Connection::open_in_memory()?,
            None,
            RuntimeConfig::default(),
        )
    }
    fn from_connection(
        conn: Connection,
        owner: Option<File>,
        runtime: RuntimeConfig,
    ) -> rusqlite::Result<Self> {
        let mut conn = conn;
        init(&mut conn, false)?;
        Ok(Self {
            db: Arc::new(Database {
                conn: Mutex::new(conn),
                _owner: owner,
                runtime,
            }),
        })
    }
    pub async fn agent(&self, id: &str) -> SdkResult<Agent> {
        let conn = self.db.lock().map_err(|_| ERR)?;
        agent(&conn, id)
    }
    pub fn session_env(&self, id: i64) -> SdkResult<String> {
        let conn = self.db.lock().map_err(|_| ERR)?;
        env_key(&conn, id)
    }
    pub async fn register(&self, input: &Agent) -> SdkResult<Agent> {
        if input.id.is_empty()
            || input.id.len() > 64
            || !input
                .id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        {
            return Err(Error::Invalid);
        }
        let conn = self.db.lock().map_err(|_| ERR)?;
        conn.execute(
            "INSERT INTO agents(id) VALUES(?) ON CONFLICT(id) DO NOTHING",
            params![input.id],
        )
        .map_err(|_| ERR)?;
        Ok(input.clone())
    }

    pub async fn session(&self, input: &SessionInput) -> SdkResult<Session> {
        if input.agent_id.trim().is_empty() || input.request_id.trim().is_empty() {
            return Err(Error::Invalid);
        }
        let conn = self.db.lock().map_err(|_| ERR)?;
        let agent = agent(&conn, &input.agent_id)?;
        let id=conn.query_row(
 "INSERT INTO sessions(request,agent) VALUES(?,?) ON CONFLICT(request) DO UPDATE SET request=excluded.request WHERE agent=excluded.agent RETURNING id",
 params![input.request_id,input.agent_id],|r|r.get(0)).optional().map_err(|_|ERR)?.ok_or(Error::Conflict)?;
        Ok(Session {
            id,
            agent,
            client: self.clone(),
        })
    }
}

fn env_key(c: &Connection, id: i64) -> SdkResult<String> {
    c.query_row("SELECT env_key FROM sessions WHERE id=?", [id], |r| {
        r.get(0)
    })
    .optional()
    .map_err(|_| ERR)?
    .ok_or(Error::NotFound)
}
#[cfg(test)]
mod integration {
    use super::*;
    fn fixture() -> Client {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        // Seed confirmed ACP results so replay tests never contact the provider.
        conn.execute_batch(r#"INSERT INTO agents VALUES('a'),('max');
            INSERT INTO sessions(id,request,agent) VALUES(1,'s','a'),(2,'task1','max');
            INSERT INTO runs VALUES(1,1,'r','test'),(2,1,'next','changed'),(3,2,'r','one');
            INSERT INTO message_results SELECT id,'done','{"answer":"ok","model":"fixture"}' FROM runs;"#).unwrap();
        Client::from_connection(conn, None, RuntimeConfig::default()).unwrap()
    }
    #[tokio::test]
    async fn replay_and_conflict() {
        let client = fixture();
        for id in ["a", "b"] {
            client.register(&Agent { id: id.into() }).await.unwrap();
        }
        let mut spec = SessionInput {
            agent_id: "a".into(),
            request_id: "s".into(),
        };
        let id = client.session(&spec).await.unwrap().id;
        assert_eq!(client.session(&spec).await.unwrap().id, id);
        spec.agent_id = "b".into();
        assert_eq!(client.session(&spec).await.unwrap_err(), Error::Conflict);
        let session = client.get_session(id).unwrap();
        let mut input = Message::new("r", "test");
        let first = session.send(&input).await.unwrap();
        assert_eq!(session.send(&input).await.unwrap(), first);
        input.text = "changed".into();
        assert_eq!(session.send(&input).await.unwrap_err(), Error::Conflict);
        input.request_id = "next".into();
        let next = session.send(&input).await.unwrap();
        assert_eq!(next.output.answer, "ok");
    }
    #[tokio::test]
    async fn immutable_agents_and_separate_histories() {
        let c = fixture();
        assert_eq!(
            c.register(&Agent {
                id: "bad id".into(),
            })
            .await
            .unwrap_err(),
            Error::Invalid
        );
        let mut spec = SessionInput {
            agent_id: "unknown".into(),
            request_id: "task1".into(),
        };
        assert_eq!(c.session(&spec).await.unwrap_err(), Error::NotFound);
        spec.agent_id = "max".into();
        let mut a = Agent { id: "max".into() };
        assert_eq!(c.register(&a).await.unwrap(), a);
        assert_eq!(c.register(&a).await.unwrap(), a);
        let first = c.session(&spec).await.unwrap();
        assert_eq!(c.agent("max").await.unwrap(), first.agent);
        assert_eq!(c.session(&spec).await.unwrap().id, first.id);
        spec.request_id = "task2".into();
        let second = c.session(&spec).await.unwrap();
        a.id = "worker".into();
        c.register(&a).await.unwrap();
        spec.agent_id = a.id.clone();
        spec.request_id = "task3".into();
        assert_eq!(c.session(&spec).await.unwrap().agent, a);
        assert_ne!(first.id, second.id);
        first.send(&Message::new("r", "one")).await.unwrap();
        assert_eq!(second.events().await.unwrap().len(), 1);
    }
}

#[cfg(test)]
mod lifecycle_tests {
    use super::*;

    #[tokio::test]
    async fn sqlite_owner_is_exclusive_and_session_keys_survive_reopen() {
        let dir = std::env::temp_dir().join(format!(
            "embedded-sdk-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("agents.db");
        let c = Client::open(&path).unwrap();
        c.db.lock()
            .unwrap()
            .execute_batch(
                "INSERT INTO agents VALUES('leo');
             INSERT INTO sessions(id,request,agent) VALUES(1,'topic','leo')",
            )
            .unwrap();
        let stored: String =
            c.db.lock()
                .unwrap()
                .query_row("SELECT env_key FROM sessions WHERE id=1", [], |row| {
                    row.get(0)
                })
                .unwrap();
        assert_eq!(stored, c.session_env(1).unwrap());
        let key = c.session_env(1).unwrap();
        assert_eq!(key.len(), 32);
        assert!(
            key.bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        let other = c.clone();
        drop(c);
        assert!(Client::open(&path).is_err());
        drop(other);
        let c = Client::open(&path).unwrap();
        assert_eq!(key, c.session_env(1).unwrap());
        let child = c
            .session(&SessionInput {
                agent_id: "leo".into(),
                request_id: "branch".into(),
            })
            .await
            .unwrap();
        assert_ne!(key, c.session_env(child.id).unwrap());
        c.archive(1).await.unwrap();
        c.delete_session(1).await.unwrap();
        assert_eq!(c.session_env(1), Err(Error::NotFound));
        drop(c);
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_file(path.with_added_extension("lock")).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[tokio::test]
    async fn explicit_hour_is_not_capped_by_an_implicit_deadline() {
        let c = Client::in_memory().unwrap();
        c.register(&Agent { id: "dev".into() }).await.unwrap();
        let p = Profile {
            timeout_seconds: Some(3600),
            ..Default::default()
        };
        c.configure("dev", &p).await.unwrap();
        assert_eq!(c.profile("dev").await.unwrap().timeout_seconds, Some(3600));
    }

    #[tokio::test]
    async fn builtin_adapters_are_configurable() {
        let c = Client::in_memory().unwrap();
        c.register(&Agent { id: "dev".into() }).await.unwrap();
        for adapter in ["dsh", "codex", "mcode"] {
            let p = Profile {
                adapter: Some(adapter.into()),
                ..Default::default()
            };
            c.configure("dev", &p).await.unwrap();
            assert_eq!(c.profile("dev").await.unwrap(), p);
        }
    }
}
