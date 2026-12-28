use super::*;
use managed_agents_sdk::sessions::{Mount, WorkspaceSpec};

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Mode {
    Readonly,
    Shared,
    Use,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    id: i64,
    mode: Mode,
}

pub(super) fn target(id: i64) -> String {
    format!("/workspace/{id}")
}

pub(super) fn secret_target(key: &str) -> String {
    format!("/run/secrets/{key}")
}

fn resolve(db: &Connection, g: &Grant, primary: Option<i64>) -> Result<resources::Resolved> {
    let resolved = resources::resolve(db, g.id)?;
    match (&resolved.use_target, g.mode) {
        (Some(_), Mode::Use) if primary != Some(g.id) => Ok(resolved),
        (None, Mode::Shared | Mode::Readonly) => Ok(resolved),
        _ => Err(BAD),
    }
}

pub(super) fn validate(db: &Connection, grants: &[Grant], primary: Option<i64>) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    let mut keys = std::collections::HashSet::new();
    for grant in grants {
        if !seen.insert(grant.id) {
            return Err(BAD);
        }
        if let Some(key) = resolve(db, grant, primary)?.use_target
            && !keys.insert(key)
        {
            return Err(CONFLICT);
        }
    }
    if primary.is_some_and(|id| !seen.contains(&id)) {
        return Err(BAD);
    }
    Ok(())
}

fn add(spec: &mut WorkspaceSpec, id: i64, source: String, readonly: bool) {
    let target = target(id);
    match spec.mounts.binary_search_by(|m| m.target.cmp(&target)) {
        Ok(i) => spec.mounts[i].readonly |= readonly,
        Err(i) => spec.mounts.insert(
            i,
            Mount {
                source,
                target,
                readonly,
            },
        ),
    }
}

pub(super) fn merge(
    db: &Connection,
    ctx: &mut Conversation,
    grants: &[Grant],
    primary: Option<i64>,
) -> Result<()> {
    for g in grants {
        let resources::Resolved {
            name,
            path,
            use_target,
        } = resolve(db, g, primary)?;
        if let Some(target) = use_target {
            match ctx
                .settings
                .workspace
                .mounts
                .binary_search_by(|m| m.target.cmp(&target))
            {
                Ok(i) if ctx.settings.workspace.mounts[i].source != path => return Err(CONFLICT),
                Ok(_) => (),
                Err(i) => {
                    if let Some(key) = target.strip_prefix("/run/secrets/") {
                        ctx.settings
                            .instructions
                            .push_str(&format!("\n凭据环境变量 {key}：{}", json!(name)));
                    }
                    ctx.settings.workspace.mounts.insert(
                        i,
                        Mount {
                            source: path,
                            target,
                            readonly: true,
                        },
                    );
                }
            }
            continue;
        }
        if !ctx
            .settings
            .workspace
            .mounts
            .iter()
            .any(|m| m.source == path)
        {
            ctx.settings.instructions.push_str(&format!(
                "\n目录 {} 对应 {}。",
                json!(name),
                target(g.id)
            ));
        }
        add(
            &mut ctx.settings.workspace,
            g.id,
            path,
            matches!(g.mode, Mode::Readonly),
        );
    }
    if let Some(id) = primary {
        if !grants.iter().any(|g| g.id == id) {
            return Err(BAD);
        }
        ctx.settings.workspace.cwd = target(id);
    }
    Ok(())
}

// These directories have server-issued identities and never appear in the grant picker.
pub(super) fn directory(kind: &str, id: &str) -> Result<String> {
    use std::{fs, os::unix::fs::DirBuilderExt};
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(BAD);
    }
    let mut path = resources::managed_root()?;
    for part in [kind, id] {
        path.push(part);
        match fs::DirBuilder::new().mode(0o700).create(&path) {
            Ok(()) => (),
            Err(e)
                if e.kind() == std::io::ErrorKind::AlreadyExists
                    && path.symlink_metadata().is_ok_and(|s| s.is_dir()) => {}
            Err(_) => return Err(ERR),
        }
    }
    path.into_os_string().into_string().map_err(|_| ERR)
}

fn mount(ctx: &mut Conversation, source: String, target: &str, readonly: bool) {
    ctx.settings.workspace.mounts.push(Mount {
        source,
        target: target.into(),
        readonly,
    });
}

pub(super) fn config(
    db: &Connection,
    ctx: &mut Conversation,
    id: Option<i64>,
    harness: &str,
) -> Result<()> {
    if let Some(id) = id {
        let dir = resources::resolve(db, id)?;
        if dir.use_target.is_some() {
            return Err(BAD);
        }
        mount(ctx, dir.path, "/harness-config", harness != "codex");
        ctx.settings
            .workspace
            .mounts
            .sort_by(|a, b| a.target.cmp(&b.target));
    }
    Ok(())
}

pub(super) fn defaults(ctx: &mut Conversation, member: &str, group: Option<i64>) -> Result<()> {
    ctx.settings.workspace.cwd = "/work".into();
    mount(ctx, directory("employees", member)?, "/personal", false);
    ctx.settings
        .instructions
        .push_str("\n/personal/AGENTS.md 个人指南（跨群持久目录）");
    if let Some(id) = group {
        mount(ctx, directory("groups", &id.to_string())?, "/shared", false);
        ctx.settings
            .instructions
            .push_str("\n/shared/AGENTS.md 群指南（共享目录）");
    }
    ctx.settings
        .workspace
        .mounts
        .sort_by(|a, b| a.target.cmp(&b.target));
    Ok(())
}

pub(super) fn session(ctx: &mut Conversation, id: i64) -> Result<()> {
    let review = ctx
        .settings
        .workspace
        .mounts
        .iter()
        .any(|m| m.target == "/delivery");
    mount(
        ctx,
        directory("sessions", &id.to_string())?,
        "/work",
        review,
    );
    ctx.settings
        .instructions
        .push_str("\n/work 会话工作区。项目指南位于项目目录的 AGENTS.md。");

    Ok(())
}

pub(super) fn review(ctx: &mut Conversation, work: i64) -> Result<()> {
    mount(
        ctx,
        directory("sessions", &work.to_string())?,
        "/delivery",
        true,
    );
    for m in &mut ctx.settings.workspace.mounts {
        if !matches!(m.target.as_str(), "/personal" | "/harness-config") {
            m.readonly = true
        }
    }
    ctx.settings
        .instructions
        .push_str("\n/delivery 是执行者本次任务的工作区。复核期间交付目录与项目目录均为只读。");
    if ctx.settings.workspace.cwd == "/work" {
        ctx.settings.workspace.cwd = "/delivery".into()
    }
    Ok(())
}

pub(super) fn task(app: &App, d: &Draft, work: Option<i64>) -> Result<Conversation> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let mut ctx = chat::profile(
        &db,
        d.room,
        if work.is_some() {
            &d.reviewer
        } else {
            &d.owner
        },
    )?;
    if let Some(room) = d.room {
        ctx.memory.push(chat::history(&db, room)?);
        ctx.memory
            .extend(chat::automation::recall(&db, room, &d.title)?);
    }
    merge(&db, &mut ctx, &d.resources, d.workspace)?;
    if let Some(sid) = work {
        review(&mut ctx, sid)?
    }
    Ok(ctx)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn merge_is_deterministic_and_does_not_widen_access() {
        let mut workspace = WorkspaceSpec {
            cwd: "/tmp".into(),
            mounts: vec![],
        };
        add(&mut workspace, 2, "/mnt/b".into(), false);
        add(&mut workspace, 1, "/mnt/a".into(), false);
        add(&mut workspace, 1, "/mnt/a".into(), true);
        add(&mut workspace, 1, "/mnt/a".into(), false);
        assert_eq!(workspace.mounts.len(), 2);
        assert_eq!(workspace.mounts[0].target, "/workspace/1");
        assert!(workspace.mounts[0].readonly);
        assert!(!workspace.mounts[1].readonly);
        assert_eq!(workspace.cwd, "/tmp");
    }
    #[test]
    fn rejects_removed_grant_modes_and_unassigned_cwd() {
        let db = Connection::open_in_memory().unwrap();
        assert!(serde_json::from_str::<Grant>(r#"{"id":1,"mode":"isolated"}"#).is_err());
        assert!(validate(&db, &[], Some(3)).is_err());
    }
}

#[cfg(test)]
mod config_tests {
    use super::*;
    #[test]
    fn config_is_an_existing_directory_and_does_not_become_the_project() {
        let db = Connection::open_in_memory().unwrap();
        resources::init(&db).unwrap();
        let path = resources::managed_root().unwrap().join("1");
        std::fs::create_dir(&path).unwrap();
        db.execute(
            "INSERT INTO resources VALUES(1,'profile','managed','',?)",
            [path.to_str().unwrap()],
        )
        .unwrap();
        for harness in ["pi", "dsh", "codex", "mcode"] {
            let mut ctx = Conversation::default();
            config(&db, &mut ctx, Some(1), harness).unwrap();
            assert_eq!(ctx.settings.workspace.cwd, "/tmp");
            let mount = &ctx.settings.workspace.mounts[0];
            assert_eq!(mount.target, "/harness-config");
            assert_eq!(mount.readonly, harness != "codex");
            assert!(ctx.settings.instructions.is_empty());
        }
    }
}
