use super::*;
use crate::{Adx, Environment, Result, exports};
use serde_json::{Value, json};
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf};

/// Only the creation *request* may be retried. This journal never stores a user prompt.
#[derive(Serialize, Deserialize, Default)]
#[serde(tag = "phase", rename_all = "snake_case")]
enum Phase {
    Creating {
        request_id: String,
        spec: Value,
        fresh_home: Option<String>,
    },
    #[default]
    Ready,
    Releasing,
    Mismatch,
}

#[derive(Serialize, Deserialize)]
pub struct Lease {
    #[serde(flatten)]
    pub env: Environment,
    pub workspace: WorkspaceSpec,
    #[serde(default)]
    capacity: crate::Capacity,
    pub home: Option<String>,
    adapter: String,
    image: String,
    proxy: Option<String>,
    busy: bool,
    #[serde(default)]
    state: Phase,
}

fn path(root: &Path, key: &str) -> Result<PathBuf> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid binding".into());
    }
    Ok(root.join(format!("{key}.json")))
}

fn forget(root: &Path, key: &str) -> Result<()> {
    fs::remove_file(path(root, key)?)?;
    fs::File::open(root)?.sync_all()?;
    Ok(())
}

pub(super) fn reserved_home(root: &Path, key: &str) -> Result<Option<String>> {
    let p = path(root, key)?;
    if !p.try_exists()? {
        return Ok(None);
    }
    let lease: Lease = serde_json::from_slice(&fs::read(p)?)?;
    if let Phase::Creating { fresh_home, .. } = lease.state {
        return Ok(fresh_home);
    }
    Ok(None)
}

pub fn release(root: &Path, key: &str) -> Result<()> {
    let p = path(root, key)?;
    if p.try_exists()? {
        let lease: Lease = serde_json::from_slice(&fs::read(p)?)?;
        lease.retire(root, key, &Adx::from_env()?)?;
    }
    Ok(())
}
pub fn release_all(root: &Path) -> Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    let mut failure = None;
    for entry in fs::read_dir(root)? {
        let p = entry?.path();
        if p.extension().is_some_and(|e| e == "json")
            && let Err(e) = release(
                root,
                p.file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("invalid binding")?,
            )
        {
            failure = Some(e);
        }
    }
    failure.map_or(Ok(()), Err)
}
impl Lease {
    pub fn save(&self, root: &Path, key: &str, busy: bool) -> Result<()> {
        let p = path(root, key)?;
        let tmp = p.with_extension("tmp");
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        let mut data = serde_json::to_value(self)?;
        data["busy"] = json!(busy);
        f.write_all(&serde_json::to_vec(&data)?)?;
        f.sync_all()?;
        fs::rename(tmp, p)?;
        fs::File::open(root)?.sync_all()?;
        Ok(())
    }

    fn retire(mut self, root: &Path, key: &str, adx: &Adx) -> Result<()> {
        match self.state {
            Phase::Mismatch => return Err(crate::CreateMismatch.into()),
            Phase::Creating { .. } => {
                // Cleanup must never start an environment to recover its receipt.
                let Some(row) = adx.observe(&self.env)? else {
                    return forget(root, key);
                };
                self.identify(&row)?;
            }
            _ => (),
        }
        self.state = Phase::Releasing;
        self.save(root, key, true)?;
        adx.release(&self.env)?;
        forget(root, key)
    }

    fn identify(&mut self, row: &Value) -> Result<()> {
        if row["image"] != self.image || row["creation_generation"].as_u64().is_none_or(|g| g == 0)
        {
            return Err(crate::CreateMismatch.into());
        }
        self.env.generation = row["creation_generation"].clone();
        Ok(())
    }

    fn confirm(mut self, root: &Path, key: &str) -> Result<Self> {
        self.state = Phase::Ready;
        self.busy = true;
        self.save(root, key, true)?;
        Ok(self)
    }

    // This method is entered only after the immutable create spec and ID are durable.
    fn create(mut self, root: &Path, key: &str, adx: &Adx) -> Result<Self> {
        let Phase::Creating {
            request_id, spec, ..
        } = &self.state
        else {
            return Err("missing create intent".into());
        };
        if crate::environment_id(spec)? != self.env.id {
            return Err(crate::CreateMismatch.into());
        }
        match adx.create_exact(spec, request_id) {
            Ok(env) => self.env = env,
            Err(e) if e.is::<crate::CreateRejected>() => {
                forget(root, key)?;
                return Err(e);
            }
            Err(e) if e.is::<crate::CreateMismatch>() => {
                self.state = Phase::Mismatch;
                self.save(root, key, true)?;
                return Err(e);
            }
            Err(e) => {
                // A transport failure may have hidden a successful create.
                let Some(row) = adx.observe(&self.env)? else {
                    return Err(e);
                };
                if row["status"] != "running" {
                    return Err(e);
                }
                self.identify(&row)?;
            }
        }
        self.confirm(root, key)
    }

    pub fn acquire(
        runtime: &RuntimeConfig,
        adx: &Adx,
        key: &str,
        adapter: &str,
        workspace: WorkspaceSpec,
        fresh_home: Option<String>,
    ) -> Result<(Self, bool)> {
        let root = &runtime.bindings;
        let p = path(root, key)?;
        let image = runtime
            .images
            .get(adapter)
            .ok_or("missing adapter image")?
            .clone();
        fs::create_dir_all(root)?;
        let proxy = runtime.proxy.clone();
        if p.try_exists()? {
            let mut old: Self = serde_json::from_slice(&fs::read(&p)?)?;
            let same = old.capacity == runtime.capacity
                && old.workspace == workspace
                && old.adapter == adapter
                && old.image == image
                && old.proxy == proxy;
            match &old.state {
                Phase::Creating { spec, .. }
                    if same
                        && spec["idleTimeoutSeconds"] == runtime.idle_seconds
                        && spec["pauseOptions"]["retention"]["ttlSeconds"]
                            == runtime.pause_ttl_seconds =>
                {
                    match adx.observe(&old.env)? {
                        None => return Ok((old.create(root, key, adx)?, false)),
                        Some(row)
                            if matches!(row["status"].as_str(), Some("running" | "paused")) =>
                        {
                            old.identify(&row)?;
                            adx.check(&old.env, "true")?;
                            return Ok((old.confirm(root, key)?, true));
                        }
                        Some(row) if row["status"] == "failed" => (),
                        _ => return Err("environment creation in progress".into()),
                    }
                }
                Phase::Ready if same && !old.busy && adx.exists(&old.env)? => {
                    adx.check(&old.env, "true")?;
                    old.save(root, key, true)?;
                    return Ok((old, true));
                }
                _ => (),
            }
            old.retire(root, key, adx)?;
        }
        let spec = Adx::create_spec(
            &image,
            &workspace,
            runtime.idle_seconds,
            runtime.pause_ttl_seconds,
            runtime.capacity,
        )?;
        let env = Environment {
            id: crate::environment_id(&spec)?,
            generation: Value::Null,
        };
        let lease = Self {
            env,
            workspace,
            capacity: runtime.capacity,
            home: None,
            adapter: adapter.into(),
            image,
            proxy,
            busy: true,
            state: Phase::Creating {
                request_id: uuid::Uuid::new_v4().to_string(),
                spec,
                fresh_home,
            },
        };
        lease.save(root, key, true)?;
        Ok((lease.create(root, key, adx)?, false))
    }
    pub fn envs(&self) -> Value {
        match &self.proxy {
            Some(p) => {
                json!({"HTTP_PROXY":p,"HTTPS_PROXY":p,"http_proxy":p,"https_proxy":p,"NO_PROXY":"127.0.0.1,localhost,::1","no_proxy":"127.0.0.1,localhost,::1"})
            }
            None => json!({}),
        }
    }
    pub fn keys(&self) -> Vec<&str> {
        self.workspace
            .mounts
            .iter()
            .filter_map(|m| m.target.strip_prefix("/run/secrets/"))
            .collect()
    }
    pub fn redact(&self, text: String) -> Result<String> {
        self.mask(text, false)
    }
    pub fn preview(&self, text: String) -> Result<String> {
        self.mask(text, true)
    }
    fn mask(&self, mut text: String, partial: bool) -> Result<String> {
        for m in &self.workspace.mounts {
            if m.target.starts_with("/run/secrets/") {
                let s = fs::read_to_string(Path::new(&m.source).join("value"))?;
                if !s.is_empty() {
                    let secret = s.trim_end();
                    if secret.is_empty() {
                        continue;
                    }
                    text = text.replace(secret, "[redacted]");
                    // Never stream the beginning of a credential split across ACP chunks.
                    if partial
                        && let Some((len, _)) = secret
                            .char_indices()
                            .rev()
                            .find(|(i, _)| *i > 0 && text.ends_with(&secret[..*i]))
                    {
                        text.truncate(text.len() - len);
                    }
                }
            }
        }
        Ok(text)
    }
}
pub fn exec(root: &Path, key: &str, command: String, tail: Option<usize>) -> Result<CommandOutput> {
    let lease: Lease = serde_json::from_slice(&fs::read(path(root, key)?)?)?;
    let adx = Adx::from_env()?;
    if lease.busy || !adx.exists(&lease.env)? {
        return Err("environment unavailable".into());
    }
    let cmd = format!("{}{}", exports(&lease.keys())?, command);
    let mut envs = lease.envs();
    if let Some(home) = &lease.home {
        envs["HOME"] = json!(home);
    }
    let v = adx.exec_timeout(&lease.env, &lease.workspace.cwd, &cmd, &envs, 300)?;
    let raw = lease.redact(format!(
        "{}{}",
        v["stdout"].as_str().unwrap_or_default(),
        v["stderr"].as_str().unwrap_or_default()
    ))?;
    let stdout = match tail {
        Some(limit) => raw
            .chars()
            .skip(raw.chars().count().saturating_sub(limit))
            .collect(),
        None => raw,
    };
    Ok(CommandOutput {
        command,
        environment_id: lease.env.id,
        exit_code: serde_json::from_value(v["exit_code"].clone())?,
        stdout,
    })
}

#[cfg(test)]
mod tests;
