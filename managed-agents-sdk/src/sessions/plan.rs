//! Offline resolution and opt-in diagnostics. Neither operation starts work.
use super::*;
use crate::{Adx, acp::adapters::adapter};
use std::{collections::HashSet, fs, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigIssue {
    Adapter,
    Image,
    Workspace,
    Mcp,
    ReasoningEffort,
    Adx,
}

/// Deliberately omits host paths, instructions, authentication and MCP endpoints.
#[derive(Debug, Clone, Serialize)]
pub struct ExecutionPlan {
    pub adapter: String,
    pub image: String,
    pub model: String,
    pub reasoning_effort: String,
    pub timeout_seconds: Option<u64>,
    pub capacity: crate::Capacity,
    pub idle_seconds: u64,
    pub pause_ttl_seconds: u64,
    pub permission: crate::PermissionPolicy,
    pub capabilities: Capabilities,
    pub mounts: usize,
    pub mcp_servers: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    MountSource,
    HarnessConfig,
    SecretFile,
    Adx,
    ImagePull,
    ModelAccess,
    MountPolicy,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passed,
    Failed,
    Deferred,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub kind: CheckKind,
    /// Index in the caller's mount list, never its host path.
    pub mount_index: Option<usize>,
    pub status: CheckStatus,
}
#[derive(Debug, Serialize)]
pub struct DoctorReport {
    pub plan: ExecutionPlan,
    pub checks: Vec<Check>,
}
impl DoctorReport {
    /// True if every check that could be performed passed. Deferred checks remain unverified.
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.status != CheckStatus::Failed)
    }
}

pub(super) fn resolve(
    runtime: &RuntimeConfig,
    p: &Profile,
    c: &SessionConfig,
) -> SdkResult<ExecutionPlan> {
    let id = p.adapter_id();
    let capabilities = capabilities(id).ok_or(Error::Configuration(ConfigIssue::Adapter))?;
    let image = runtime
        .images
        .get(id)
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_whitespace) && !s.contains("://"))
        .ok_or(Error::Configuration(ConfigIssue::Image))?;
    if !p.reasoning_effort.is_empty()
        && !reasoning_efforts(id).contains(&p.reasoning_effort.as_str())
    {
        return Err(Error::Configuration(ConfigIssue::ReasoningEffort));
    }
    if c.workspace.mounts_json().is_err()
        || c.workspace.mounts.iter().any(|m| {
            Path::new(&m.target).starts_with("/agent-state")
                || m.target
                    .strip_prefix("/run/secrets/")
                    .is_some_and(|k| crate::exports(&[k]).is_err())
        })
    {
        return Err(Error::Configuration(ConfigIssue::Workspace));
    }
    let mut names = HashSet::new();
    for m in &c.mcp_servers {
        if m.name.trim().is_empty()
            || !names.insert(&m.name)
            || !reqwest::Url::parse(&m.url)
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
            || m.headers.iter().any(|(k, v)| {
                reqwest::header::HeaderName::from_bytes(k.as_bytes()).is_err()
                    || reqwest::header::HeaderValue::from_str(v).is_err()
            })
        {
            return Err(Error::Configuration(ConfigIssue::Mcp));
        }
    }
    Ok(ExecutionPlan {
        adapter: id.to_owned(),
        image: image.clone(),
        model: p.model.clone(),
        reasoning_effort: p.reasoning_effort.clone(),
        timeout_seconds: runtime.execution_limit(p),
        capacity: runtime.capacity,
        idle_seconds: runtime.idle_seconds,
        pause_ttl_seconds: runtime.pause_ttl_seconds,
        permission: runtime.permission,
        capabilities,
        mounts: c.workspace.mounts.len(),
        mcp_servers: c.mcp_servers.len(),
    })
}

fn readable(file: &Path) -> bool {
    file.is_file() && fs::metadata(file).is_ok_and(|m| m.len() > 0) && fs::File::open(file).is_ok()
}
async fn inspect(plan: ExecutionPlan, c: SessionConfig) -> SdkResult<DoctorReport> {
    tokio::task::spawn_blocking(move || {
        let mut checks = Vec::new();
        let mut add = |kind, mount_index, ok: Option<bool>| {
            checks.push(Check {
                kind,
                mount_index,
                status: match ok {
                    Some(true) => CheckStatus::Passed,
                    Some(false) => CheckStatus::Failed,
                    None => CheckStatus::Deferred,
                },
            })
        };
        let a = adapter(&plan.adapter).ok_or(Error::Configuration(ConfigIssue::Adapter))?;
        let mut config = false;
        for (i, m) in c.workspace.mounts.iter().enumerate() {
            let dir = Path::new(&m.source);
            add(
                CheckKind::MountSource,
                Some(i),
                Some(fs::read_dir(dir).is_ok()),
            );
            if m.target == "/harness-config" {
                config = true;
                add(
                    CheckKind::HarnessConfig,
                    Some(i),
                    Some(a.config_files.iter().all(|name| readable(&dir.join(name)))),
                );
            }
            if m.target.starts_with("/run/secrets/") {
                add(
                    CheckKind::SecretFile,
                    Some(i),
                    Some(readable(&dir.join("value"))),
                );
            }
        }
        if !config {
            add(
                CheckKind::HarnessConfig,
                None,
                a.config_required.then_some(false),
            );
        }
        let available = Adx::from_env()
            .and_then(|a| {
                a.request(
                    reqwest::Method::GET,
                    "/api/environment/v1/capabilities",
                    serde_json::Value::Null,
                    5,
                )
            })
            .is_ok_and(|v| v["capabilities"].is_array());
        add(CheckKind::Adx, None, Some(available));
        for k in [
            CheckKind::ImagePull,
            CheckKind::ModelAccess,
            CheckKind::MountPolicy,
        ] {
            add(k, None, None);
        }
        Ok(DoctorReport { plan, checks })
    })
    .await
    .map_err(|_| ERR)?
}
impl Client {
    /// Resolve the current agent defaults without creating a Session.
    pub fn plan(&self, agent_id: &str, config: &SessionConfig) -> SdkResult<ExecutionPlan> {
        let conn = self.db.lock().map_err(|_| ERR)?;
        let p = profiles::get_profile(&conn, agent_id)?;
        if p.disabled {
            return Err(Error::Forbidden);
        }
        resolve(&self.db.runtime, &p, config)
    }
    /// Check local mount/config readability and the authenticated ADX capabilities endpoint.
    pub async fn doctor(&self, agent_id: &str, config: &SessionConfig) -> SdkResult<DoctorReport> {
        inspect(self.plan(agent_id, config)?, config.clone()).await
    }
}
impl Session {
    fn planned(&self) -> SdkResult<(ExecutionPlan, SessionConfig)> {
        let db = &self.client.db;
        let conn = db.lock().map_err(|_| ERR)?;
        let agent = live::idle(&conn, self.id)?;
        if profiles::get_profile(&conn, &agent.id)?.disabled {
            return Err(Error::Forbidden);
        }
        let p = events::snapshot(&conn, self.id)?;
        let config = session::settings(&conn, self.id)?;
        Ok((resolve(&db.runtime, &p, &config)?, config))
    }
    /// Resolve the pinned profile of an idle session, without refreshing it.
    pub fn plan(&self) -> SdkResult<ExecutionPlan> {
        Ok(self.planned()?.0)
    }
    pub async fn doctor(&self) -> SdkResult<DoctorReport> {
        let (plan, c) = self.planned()?;
        inspect(plan, c).await
    }
}
