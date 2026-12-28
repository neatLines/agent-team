use super::*;
use crate::{Adx, Environment, Result, exports};
use serde_json::{Value, json};
use std::{fs, io::Write, os::unix::fs::OpenOptionsExt, path::PathBuf};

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
}
fn path(root: &Path, key: &str) -> Result<PathBuf> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid binding".into());
    }
    Ok(root.join(format!("{key}.json")))
}
pub fn release(root: &Path, key: &str) -> Result<()> {
    let p = path(root, key)?;
    if p.try_exists()? {
        let env: Environment = serde_json::from_slice(&fs::read(&p)?)?;
        Adx::from_env()?.release(&env)?;
        fs::remove_file(p)?;
    }
    Ok(())
}
pub fn release_all(root: &Path) -> Result<()> {
    if !root.try_exists()? {
        return Ok(());
    }
    for entry in fs::read_dir(root)? {
        let p = entry?.path();
        if p.extension().is_some_and(|e| e == "json") {
            release(
                root,
                p.file_stem()
                    .and_then(|s| s.to_str())
                    .ok_or("invalid binding")?,
            )?
        }
    }
    Ok(())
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
        fs::rename(tmp, p)?;
        Ok(())
    }
    pub fn acquire(
        runtime: &RuntimeConfig,
        adx: &Adx,
        key: &str,
        adapter: &str,
        workspace: WorkspaceSpec,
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
            let old: Self = serde_json::from_slice(&fs::read(&p)?)?;
            if !old.busy
                && old.capacity == runtime.capacity
                && old.workspace == workspace
                && old.adapter == adapter
                && old.image == image
                && old.proxy == proxy
                && adx.exists(&old.env)?
            {
                adx.check(&old.env, "true")?;
                old.save(root, key, true)?;
                return Ok((old, true));
            }
            adx.release(&old.env)?;
            fs::remove_file(p)?;
        }
        let env = adx.create_with_capacity(
            &image,
            &workspace,
            runtime.idle_seconds,
            runtime.pause_ttl_seconds,
            runtime.capacity,
        )?;
        let lease = Self {
            env,
            workspace,
            capacity: runtime.capacity,
            home: None,
            adapter: adapter.into(),
            image,
            proxy,
            busy: true,
        };
        if let Err(err) = lease.save(root, key, true) {
            adx.release(&lease.env)?;
            return Err(err);
        }
        Ok((lease, false))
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
pub fn exec(root: &Path, key: &str, command: String) -> Result<CommandOutput> {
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
    let stdout = raw
        .chars()
        .skip(raw.chars().count().saturating_sub(8000))
        .collect();
    Ok(CommandOutput {
        command,
        environment_id: lease.env.id,
        exit_code: serde_json::from_value(v["exit_code"].clone())?,
        stdout,
    })
}
