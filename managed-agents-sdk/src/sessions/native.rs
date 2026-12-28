use super::*;
use serde_json::json;
use std::{fs, os::unix::fs::DirBuilderExt};
use uuid::Uuid;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Checkpoint {
    pub adapter: String,
    pub session: String,
    pub dir: UuidString,
    pub commit: Option<String>,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub cwd_mount: Option<Mount>,
}

// Never interpret arbitrary persisted data as a path segment.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct UuidString(String);
impl UuidString {
    fn segment(&self) -> SdkResult<String> {
        Uuid::parse_str(&self.0)
            .map(|id| id.to_string())
            .map_err(|_| Error::RecoveryRequired)
    }
}
pub(super) struct Native {
    pub home: String,
    pub fresh_home: Option<String>,
    pub session: Option<String>,
    dir: UuidString,
    marker: PathBuf,
    adapter: String,
    instructions: String,
    pub prompt: String,
    cwd_mount: Option<Mount>,
}

impl Native {
    pub fn prepare(
        runtime: &RuntimeConfig,
        key: &str,
        workspace: &mut WorkspaceSpec,
        prior: Option<&Checkpoint>,
        profile: &Profile,
        ctx: &RunContext,
        message: &str,
    ) -> SdkResult<Self> {
        let adapter = profile.adapter_id();
        let root = runtime
            .native_root
            .clone()
            .unwrap_or_else(|| runtime.bindings.join("native"));
        if key.len() != 32 || !key.bytes().all(|v| v.is_ascii_hexdigit()) {
            return Err(ERR);
        }
        let path = root.join(key);
        let reserved = if prior.is_none() {
            lease::reserved_home(&runtime.bindings, key).map_err(|_| Error::Environment)?
        } else {
            None
        };
        let dir = match (prior, &reserved) {
            (Some(cp), _) => cp.dir.clone(),
            (_, Some(home)) => UuidString(home.clone()),
            _ => UuidString(Uuid::new_v4().to_string()),
        };
        let segment = dir.segment()?;
        let marker = path.join(format!("commit-{segment}"));
        // Only the current native home is visible to the guest. The receipt marker
        // and any retired homes stay outside its bind mount.
        let mount = path.join(&segment);
        if let Some(old) = prior
            && (old.adapter != adapter
                || old.session.is_empty()
                || !mount.symlink_metadata().is_ok_and(|m| m.is_dir())
                || old.commit.as_ref().is_none_or(|expected| {
                    fs::read_to_string(&marker).as_ref().ok() != Some(expected)
                }))
        {
            return Err(Error::RecoveryRequired);
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&path)
            .map_err(|_| Error::Unavailable)?;
        if !path.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(Error::Unavailable);
        }
        if reserved.is_some() && !mount.symlink_metadata().is_ok_and(|m| m.is_dir()) {
            return Err(Error::RecoveryRequired);
        }
        if prior.is_none() && reserved.is_none() {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(&mount)
                .map_err(|_| Error::Unavailable)?;
        }
        let source = mount
            .canonicalize()
            .map_err(|_| Error::Unavailable)?
            .into_os_string()
            .into_string()
            .map_err(|_| Error::Invalid)?;
        let cwd_mount = workspace
            .mounts
            .iter()
            .find(|m| m.target == workspace.cwd)
            .cloned();
        workspace.mounts.push(Mount {
            source,
            target: "/agent-state".into(),
            readonly: false,
        });
        let instructions = [profile.instructions.as_str(), ctx.instructions.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        let prompt = if !instructions.is_empty()
            && prior.is_none_or(|old| old.instructions != instructions)
        {
            format!("{instructions}\n\n{message}")
        } else {
            message.to_owned()
        };
        Ok(Self {
            fresh_home: prior.is_none().then_some(segment),
            home: "/agent-state/home".into(),
            cwd_mount,
            dir,
            session: prior.map(|p| p.session.clone()),
            marker,
            adapter: adapter.to_owned(),
            instructions,
            prompt,
        })
    }

    pub fn workspace_status(&self, old: Option<&Checkpoint>, reused: bool) -> &'static str {
        match (&self.cwd_mount, old) {
            (None, _) if reused => "temporary_reused",
            (None, _) => "temporary_new",
            (Some(_), None) => "mounted",
            (Some(current), Some(last)) if last.cwd_mount.as_ref() == Some(current) => "same_mount",
            _ => "mount_changed",
        }
    }

    fn checkpoint(&self, session: String, commit: Option<String>) -> Checkpoint {
        Checkpoint {
            adapter: self.adapter.clone(),
            session,
            dir: self.dir.clone(),
            commit,
            cwd_mount: self.cwd_mount.clone(),
            instructions: self.instructions.clone(),
        }
    }
    /// Persist the native identity before any prompt bytes can be sent.
    pub fn ready(&self, db: &Db, sid: i64, request: &str, id: String) -> SdkResult<()> {
        let mut c = db.lock().map_err(|_| ERR)?;
        let tx = c.transaction().map_err(|_| ERR)?;
        save(&tx, sid, &self.checkpoint(id, None))?;
        let kind = if self.session.is_some() {
            EventKind::ContextResumed
        } else {
            EventKind::ContextCreated
        };
        events::record(
            &tx,
            sid,
            Some(request),
            kind,
            json!({"adapter":self.adapter}),
        )?;
        tx.commit().map_err(|_| ERR)
    }
    pub fn confirm(&self, id: String) -> SdkResult<Checkpoint> {
        let commit = Uuid::new_v4().to_string();
        let temp = self.marker.with_extension(&commit);
        fs::write(&temp, &commit).map_err(|_| Error::Unavailable)?;
        fs::rename(&temp, &self.marker).map_err(|_| Error::Unavailable)?;
        Ok(self.checkpoint(id, Some(commit)))
    }
}
pub(super) fn save(c: &Connection, sid: i64, checkpoint: &Checkpoint) -> SdkResult<()> {
    c.execute("INSERT INTO checkpoints(sid,body) VALUES(?,?) ON CONFLICT(sid) DO UPDATE SET body=excluded.body",
    params![sid,serde_json::to_string(checkpoint).map_err(|_|ERR)?]).map_err(|_|ERR)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workdir_and_native_history_are_independent() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let config = RuntimeConfig {
            native_root: Some(root.clone()),
            ..Default::default()
        };
        let key = Uuid::new_v4().simple().to_string();
        let prepare = |source: &str, prior: Option<&Checkpoint>| {
            let mut w = WorkspaceSpec {
                cwd: "/work".into(),
                mounts: vec![Mount {
                    source: source.into(),
                    target: "/work".into(),
                    readonly: false,
                }],
            };
            let native = Native::prepare(
                &config,
                &key,
                &mut w,
                prior,
                &Profile::default(),
                &RunContext::default(),
                "hello",
            )
            .unwrap();
            (native, w.mounts.pop().unwrap())
        };
        let (first, old_mount) = prepare("/a", None);
        let cp = first.confirm("native".into()).unwrap();
        let (resumed, same) = prepare("/b", Some(&cp));
        assert_eq!(old_mount, same);
        assert_eq!(resumed.workspace_status(Some(&cp), false), "mount_changed");
        let (_, fresh) = prepare("/b", None);
        assert_ne!(fresh.source, old_mount.source);
        assert!(!first.marker.starts_with(&old_mount.source));
        std::fs::remove_dir_all(root).unwrap();
    }
}
