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
    pub instructions: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Message {
    pub request_id: String,
    pub text: String,
    pub memory: Vec<String>,
    pub messages: Vec<ExternalMessage>,
}
impl Message {
    pub fn new(request_id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            request_id: request_id.into(),
            text: text.into(),
            ..Self::default()
        }
    }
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
        let c = self.client.db.lock().map_err(|_| ERR)?;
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
        c.execute(
            "UPDATE sessions SET config=? WHERE id=?",
            params![body, self.id],
        )
        .map_err(|_| ERR)?;
        Ok(())
    }
    pub fn config(&self) -> SdkResult<SessionConfig> {
        let c = self.client.db.lock().map_err(|_| ERR)?;
        settings(&c, self.id)
    }
    pub(super) fn input(&self, message: &Message) -> SdkResult<RunInput> {
        let SessionConfig {
            workspace,
            instructions,
        } = self.config()?;
        Ok(RunInput {
            request_id: message.request_id.clone(),
            message: message.text.clone(),
            context: RunContext {
                workspace,
                instructions,
                memory: message.memory.clone(),
                messages: message.messages.clone(),
            },
        })
    }
    pub async fn send(&self, message: &Message) -> SdkResult<Event> {
        self.client.run_owned(self.id, self.input(message)?).await
    }
    /// Stream snapshots of this message until completion, interruption or failure.
    pub async fn send_stream(&self, message: &Message) -> SdkResult<mpsc::Receiver<Activity>> {
        let id = self.client.submit(self.id, &self.input(message)?).await?;
        self.client.watch(id).await
    }
    pub async fn events(&self) -> SdkResult<Vec<Event>> {
        self.events_after(None).await
    }
    /// Read up to 100 successful messages, optionally following a prior request ID.
    pub async fn events_after(&self, request: Option<&str>) -> SdkResult<Vec<Event>> {
        let after = if let Some(request) = request {
            let c = self.client.db.lock().map_err(|_| ERR)?;
            c.query_row(
                "SELECT id FROM runs WHERE sid=? AND request=?",
                params![self.id, request],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| ERR)?
            .ok_or(Error::NotFound)?
        } else {
            0
        };
        self.client.events(self.id, after).await
    }
    fn active(&self) -> SdkResult<i64> {
        let c = self.client.db.lock().map_err(|_| ERR)?;
        c.query_row("SELECT r.id FROM runs r JOIN message_results p ON p.run=r.id WHERE r.sid=? AND p.state='pending'",[self.id],|r|r.get(0)).optional().map_err(|_|ERR)?.ok_or(Error::Conflict)
    }
    pub async fn interrupt(&self) -> SdkResult<()> {
        self.client.cancel(self.active()?).await
    }
    pub async fn pause(&self) -> SdkResult<()> {
        self.client.pause(self.active()?).await
    }
    pub async fn resume(&self) -> SdkResult<()> {
        self.client.resume(self.active()?).await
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

impl Session {
    /// Execute a command in the existing idle ADX environment without messaging the agent.
    pub async fn exec(&self, command: String) -> SdkResult<CommandOutput> {
        if command.trim().is_empty() || command.contains('\0') || command.len() > 2048 {
            return Err(Error::Invalid);
        }
        let key = {
            let db = self.client.db.lock().map_err(|_| ERR)?;
            live::idle(&db, self.id)?;
            env_key(&db, self.id)?
        };
        let root = self.client.db.runtime.bindings.clone();
        tokio::task::spawn_blocking(move || {
            lease::exec(&root, &key, command).map_err(|_| Error::Harness)
        })
        .await
        .map_err(|_| ERR)?
    }
}
