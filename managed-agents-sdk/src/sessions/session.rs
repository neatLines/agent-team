use super::*;
use tokio::sync::mpsc;

/// A durable conversation. Clones control the same session.
#[derive(Clone)]
pub struct Session {
    pub agent: Agent,
    pub id: i64,
    pub(super) client: Client,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("id", &self.id)
            .field("agent", &self.agent)
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SessionConfig {
    pub workspace: WorkspaceSpec,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<crate::McpServer>,
    pub instructions: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Message {
    pub request_id: String,
    pub text: String,
}
impl Message {
    pub fn new(request_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            request_id: request_id.into(),
            text: text.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    pub session_id: i64,
    pub request_id: String,
}

impl Client {
    pub fn get_session(&self, id: i64) -> SdkResult<Session> {
        let c = self.db.lock().map_err(|_| ERR)?;
        let name: String = c
            .query_row("SELECT agent FROM sessions WHERE id=?", [id], |r| r.get(0))
            .optional()
            .map_err(|_| ERR)?
            .ok_or(Error::NotFound)?;
        Ok(Session {
            id,
            agent: agent(&c, &name)?,
            client: self.clone(),
        })
    }
}

impl Session {
    /// Update durable instructions and mounts while idle. Unchanged settings are a no-op.
    pub async fn configure(&self, config: &SessionConfig) -> SdkResult<()> {
        let body = serde_json::to_string(config).map_err(|_| ERR)?;
        let mut guard = self.client.db.lock().map_err(|_| ERR)?;
        let c = guard.transaction().map_err(|_| ERR)?;
        let current: String = c
            .query_row("SELECT config FROM sessions WHERE id=?", [self.id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|_| ERR)?
            .ok_or(Error::NotFound)?;
        if body == current {
            return Ok(());
        }
        live::idle(&c, self.id)?;
        let mut before: SessionConfig = serde_json::from_str(&current).map_err(|_| ERR)?;
        let mut after = config.clone();
        for server in before
            .mcp_servers
            .iter_mut()
            .chain(after.mcp_servers.iter_mut())
        {
            server.headers.clear();
        }
        c.execute(
            "UPDATE sessions SET config=? WHERE id=?",
            params![body, self.id],
        )
        .map_err(|_| ERR)?;
        if before != after {
            events::record(
                &c,
                self.id,
                None,
                EventKind::Configured,
                serde_json::json!({}),
            )?;
        }
        c.commit().map_err(|_| ERR)
    }
    pub fn config(&self) -> SdkResult<SessionConfig> {
        let c = self.client.db.lock().map_err(|_| ERR)?;
        settings(&c, self.id)
    }
    pub(super) fn input(&self, message: &Message) -> SdkResult<RunInput> {
        Ok(RunInput {
            request_id: message.request_id.clone(),
            message: message.text.clone(),
            context: self.config()?,
        })
    }
    pub async fn submit(&self, message: &Message) -> SdkResult<Receipt> {
        self.client.submit(self.id, &self.input(message)?).await?;
        Ok(Receipt {
            session_id: self.id,
            request_id: message.request_id.clone(),
        })
    }
    pub async fn send(&self, message: &Message) -> SdkResult<MessageResult> {
        self.send_interactive(message, Box::new(|_| None)).await
    }
    /// Callbacks run on the blocking worker. Offer input only on a steerable poll.
    pub async fn send_interactive(
        &self,
        message: &Message,
        listener: crate::Listener,
    ) -> SdkResult<MessageResult> {
        runtime::send(
            self.client.db.clone(),
            self.id,
            &self.input(message)?,
            listener,
        )
        .await
    }
    pub async fn send_stream(&self, message: &Message) -> SdkResult<mpsc::Receiver<Activity>> {
        let id = self.client.submit(self.id, &self.input(message)?).await?;
        self.client.watch(id).await
    }
    pub(super) fn input_id(&self, request: &str) -> SdkResult<i64> {
        self.client
            .db
            .lock()
            .map_err(|_| ERR)?
            .query_row(
                "SELECT id FROM runs WHERE sid=? AND request=?",
                params![self.id, request],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| ERR)?
            .ok_or(Error::NotFound)
    }
    pub fn status(&self, request: &str) -> SdkResult<Activity> {
        let id = self.input_id(request)?;
        let c = self.client.db.lock().map_err(|_| ERR)?;
        live::activity(&c, Some(id), 1)?
            .pop()
            .ok_or(Error::NotFound)
    }
    pub async fn interrupt(&self, request: &str) -> SdkResult<()> {
        self.client.cancel(self.input_id(request)?).await
    }
    pub async fn pause(&self, request: &str) -> SdkResult<()> {
        self.client.pause(self.input_id(request)?).await
    }
    pub async fn resume(&self, request: &str) -> SdkResult<()> {
        self.client.resume(self.input_id(request)?).await
    }
    pub fn environment(&self) -> EnvironmentHandle {
        EnvironmentHandle(self.clone())
    }
    pub async fn close(&self) -> SdkResult<()> {
        self.client.archive(self.id).await
    }
}

pub(super) fn settings(c: &Connection, id: i64) -> SdkResult<SessionConfig> {
    let body: String = c
        .query_row("SELECT config FROM sessions WHERE id=?", [id], |r| r.get(0))
        .optional()
        .map_err(|_| ERR)?
        .ok_or(Error::NotFound)?;
    serde_json::from_str(&body).map_err(|_| ERR)
}

#[derive(Debug, Deserialize)]
pub struct CommandOutput {
    pub environment_id: String,
    pub command: String,
    pub exit_code: i32,
    pub stdout: String,
}

pub struct EnvironmentHandle(Session);
impl EnvironmentHandle {
    /// Caller must serialize manual commands with message submission.
    pub async fn exec(&self, command: String) -> SdkResult<CommandOutput> {
        self.exec_inner(command, Some(8000)).await
    }

    /// Return all redacted output received from ADX, without the SDK log tail.
    /// Use for known file transfers. Serialize with message submission as for exec.
    pub async fn exec_full(&self, command: String) -> SdkResult<CommandOutput> {
        self.exec_inner(command, None).await
    }

    async fn exec_inner(&self, command: String, tail: Option<usize>) -> SdkResult<CommandOutput> {
        if command.trim().is_empty() || command.contains('\0') || command.len() > 2048 {
            return Err(Error::Invalid);
        }
        let key = {
            let db = self.0.client.db.lock().map_err(|_| ERR)?;
            live::idle(&db, self.0.id)?;
            env_key(&db, self.0.id)?
        };
        let root = self.0.client.db.runtime.bindings.clone();
        tokio::task::spawn_blocking(move || {
            lease::exec(&root, &key, command, tail).map_err(|_| Error::Harness)
        })
        .await
        .map_err(|_| ERR)?
    }
}
