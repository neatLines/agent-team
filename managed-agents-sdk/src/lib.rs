//! Async managed sessions and a lower-level blocking ADX client.
mod acp;
pub mod sessions;
pub use acp::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Method, blocking::Client};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{env, time::Duration};
use uuid::Uuid;
pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const API: &str = "/api/environment/v1/environments";
/// Requested ADX CPU in millicores and memory in MiB.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Capacity {
    cpu: std::num::NonZeroU32,
    memory: std::num::NonZeroU32,
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu_limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mem_limit: Option<u32>,
}
impl Capacity {
    /// Set execution ceilings in millicores and MiB. Each must cover its request.
    pub fn with_limits(mut self, cpu: u32, memory: u32) -> std::io::Result<Self> {
        if cpu < self.cpu.get() || memory < self.memory.get() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "CPU and memory limits must cover their requests",
            ));
        }
        self.cpu_limit = Some(cpu);
        self.mem_limit = Some(memory);
        Ok(self)
    }

    pub fn new(cpu: u32, memory: u32) -> std::io::Result<Self> {
        let positive = |value| {
            std::num::NonZeroU32::new(value).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "CPU and memory must be positive",
                )
            })
        };
        Ok(Self {
            cpu: positive(cpu)?,
            memory: positive(memory)?,
            cpu_limit: None,
            mem_limit: None,
        })
    }
}
impl Default for Capacity {
    fn default() -> Self {
        Self {
            cpu: std::num::NonZeroU32::new(1000).unwrap(),
            memory: std::num::NonZeroU32::new(1024).unwrap(),
            cpu_limit: None,
            mem_limit: None,
        }
    }
}
/// A host directory bound into the ADX environment.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Mount {
    pub source: String,
    pub target: String,
    pub readonly: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WorkspaceSpec {
    pub cwd: String,
    pub mounts: Vec<Mount>,
}
impl WorkspaceSpec {
    fn mounts_json(&self) -> Result<Vec<Value>> {
        let mut mounts = vec![];
        for (i, m) in self.mounts.iter().enumerate() {
            let absolute = |s: &str| {
                s.starts_with('/')
                    && !s.contains('\0')
                    && s[1..].split('/').all(|p| !matches!(p, "" | "." | ".."))
            };
            if !absolute(&m.source)
                || !absolute(&m.target)
                || self.mounts[..i].iter().any(|a| {
                    a.target == m.target
                        || a.target.starts_with(&format!("{}/", m.target))
                        || m.target.starts_with(&format!("{}/", a.target))
                })
            {
                return Err("invalid mount".into());
            }
            mounts.push(json!({"type":"bind","host_path":m.source,"target":m.target,"options":[if m.readonly{"ro"}else{"rw"}]}));
        }
        if self.cwd != "/tmp" && !self.mounts.iter().any(|m| m.target == self.cwd) {
            return Err("invalid cwd".into());
        }
        Ok(mounts)
    }
}
impl Default for WorkspaceSpec {
    fn default() -> Self {
        Self {
            cwd: "/tmp".into(),
            mounts: Vec::new(),
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Environment {
    pub id: String,
    #[serde(rename = "creationGeneration", default)]
    pub generation: Value,
}
pub struct Adx {
    client: Client,
    origin: String,
    token: String,
}
impl Adx {
    pub fn from_env() -> Result<Self> {
        let host = env::var("ADX_SERVER_ADDRESS")?;
        let local = env::var("ADX_TLS").as_deref() == Ok("0");
        let token = env::var("ADX_TOKEN")?;
        if token.is_empty()
            || host.is_empty()
            || !host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c))
            || local && !host.starts_with("127.0.0.1:")
        {
            return Err("invalid ADX configuration".into());
        }
        let scheme = if local { "http" } else { "https" };
        Ok(Self {
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .connect_timeout(Duration::from_secs(5))
                .build()?,
            origin: format!("{scheme}://{host}"),
            token,
        })
    }
    fn request(&self, m: Method, path: &str, body: Value, seconds: u64) -> Result<Value> {
        self.request_with_id(m, path, body, seconds, &Uuid::new_v4().to_string())
    }
    fn request_with_id(
        &self,
        m: Method,
        path: &str,
        body: Value,
        seconds: u64,
        request_id: &str,
    ) -> Result<Value> {
        let mut r = self
            .client
            .request(m.clone(), format!("{}{path}", self.origin))
            .header("X-Auth", &self.token)
            .header("X-Request-Id", request_id)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(seconds));
        if path.starts_with("/direct/") {
            r = r.bearer_auth(&self.token)
        }
        if !body.is_null() {
            r = r.json(&body)
        }
        let res = r.send()?;
        if res.status() == 404 && m != Method::POST {
            return Ok(Value::Null);
        }
        if !res.status().is_success() {
            let status = res.status();
            if m == Method::POST && path == API {
                let payload = res.json::<Value>().unwrap_or_default();
                let error = &payload["error"];
                if error["requestId"] == request_id
                    && error["environmentId"] == environment_id(&body)?
                    && error["outcome"] == "not_started"
                    && error["retry"] == "never"
                {
                    return Err(CreateRejected.into());
                }
            }
            return Err(format!("ADX HTTP {status}").into());
        }
        if m == Method::DELETE {
            return Ok(Value::Null);
        }
        let v: Value = res.json()?;
        if !v["error"].is_null() || !v["error_code"].is_null() {
            return Err("ADX action failed".into());
        }
        if !path.starts_with("/direct/")
            && let Some(s) = v["data"].as_str()
        {
            return Ok(serde_json::from_slice(&STANDARD.decode(s)?)?);
        }
        Ok(v)
    }
    pub fn create(
        &self,
        image: &str,
        workspace: &WorkspaceSpec,
        idle: u64,
        ttl: u64,
    ) -> Result<Environment> {
        self.create_with_capacity(image, workspace, idle, ttl, Capacity::default())
    }
    pub fn create_with_capacity(
        &self,
        image: &str,
        workspace: &WorkspaceSpec,
        idle: u64,
        ttl: u64,
        capacity: Capacity,
    ) -> Result<Environment> {
        let body = Self::create_spec(image, workspace, idle, ttl, capacity)?;
        self.create_exact(&body, &Uuid::new_v4().to_string())
    }
    fn create_spec(
        image: &str,
        workspace: &WorkspaceSpec,
        idle: u64,
        ttl: u64,
        capacity: Capacity,
    ) -> Result<Value> {
        let mounts = workspace.mounts_json()?;
        let mut body = json!({"name":format!("session-{}",Uuid::new_v4()),"namespace":"default","rootfs":{"type":"image","imageurl":image},"inheritEntrypoint":false,"failover":false,"processUser":{"uid":1000,"gid":1000},"mounts":mounts,"idleTimeoutSeconds":idle,"idleAction":"pause","pauseOptions":{"storage":"local","retention":{"kind":"ttl","ttlSeconds":ttl}},"createTimeoutSeconds":120,"initCallTimeoutSeconds":30});
        for (key, value) in serde_json::to_value(capacity)?
            .as_object()
            .ok_or("invalid capacity")?
        {
            body[key] = value.clone();
        }
        Ok(body)
    }
    fn create_exact(&self, body: &Value, request_id: &str) -> Result<Environment> {
        let v = self.request_with_id(Method::POST, API, body.clone(), 130, request_id)?;
        let id = environment_id(body)?;
        if v["environmentId"]
            .as_str()
            .is_some_and(|actual| actual != id)
            || v["requestId"]
                .as_str()
                .is_some_and(|actual| actual != request_id)
        {
            return Err(CreateMismatch.into());
        }
        if v["environmentId"] != id || v["requestId"] != request_id || v["status"] != "running" {
            return Err("missing ADX creation receipt".into());
        }
        Ok(Environment {
            id,
            generation: v["creationGeneration"].clone(),
        })
    }
    pub fn exists(&self, e: &Environment) -> Result<bool> {
        Ok(self.observe(e)?.is_some())
    }
    fn observe(&self, e: &Environment) -> Result<Option<Value>> {
        let v = self.request(
            Method::GET,
            &format!("/api/instances?instance_id={}", e.id()?),
            Value::Null,
            10,
        )?;
        if v.is_null() || v.as_array().is_some_and(Vec::is_empty) {
            return Ok(None);
        }
        if v[0]["id"] != e.id
            || (!e.generation.is_null() && v[0]["creation_generation"] != e.generation)
        {
            return Err("environment mismatch".into());
        }
        Ok((v[0]["status"] != "deleted").then(|| v[0].clone()))
    }
    pub fn release(&self, e: &Environment) -> Result<()> {
        if self.exists(e)? {
            self.request(
                Method::DELETE,
                &format!("{API}/{}", e.id()?),
                Value::Null,
                15,
            )?;
        }
        Ok(())
    }
    fn invoke(&self, e: &Environment, action: &str, args: Value, timeout: u64) -> Result<Value> {
        let route = e.id()?.replace('@', "-at-").replace(['.', '_'], "-");
        self.request(
            Method::POST,
            &format!("/direct/{route}/invoke"),
            json!({"action":action,"args":args,"requestId":Uuid::new_v4().to_string()}),
            timeout,
        )
        .map_err(|err| format!("{action}: {err}").into())
    }
    pub fn exec(&self, e: &Environment, cwd: &str, cmd: &str, envs: &Value) -> Result<Value> {
        self.exec_timeout(e, cwd, cmd, envs, 15)
    }
    fn exec_timeout(
        &self,
        e: &Environment,
        cwd: &str,
        cmd: &str,
        envs: &Value,
        seconds: u64,
    ) -> Result<Value> {
        self.invoke(
            e,
            "process.exec",
            json!({"cmd":cmd,"cwd":cwd,"timeout":seconds,"envs":envs}),
            320,
        )
    }
    pub fn check(&self, e: &Environment, cmd: &str) -> Result<()> {
        if self.exec(e, "/tmp", cmd, &json!({}))?["exit_code"] != 0 {
            return Err("guest command failed".into());
        }
        Ok(())
    }
}
impl Environment {
    fn id(&self) -> Result<&str> {
        if self.id.trim_matches('.').is_empty()
            || !self
                .id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"@.-_".contains(&c))
        {
            return Err("invalid id".into());
        }
        Ok(&self.id)
    }
}

fn environment_id(body: &Value) -> Result<String> {
    Ok(format!(
        "{}-{}",
        body["namespace"].as_str().ok_or("missing namespace")?,
        body["name"].as_str().ok_or("missing name")?
    ))
}

#[derive(Debug)]
struct CreateRejected;
impl std::fmt::Display for CreateRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ADX rejected create")
    }
}
impl std::error::Error for CreateRejected {}

#[derive(Debug)]
struct CreateMismatch;
impl std::fmt::Display for CreateMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ADX create identity mismatch")
    }
}
impl std::error::Error for CreateMismatch {}
