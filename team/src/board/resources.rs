use super::*;
use std::{collections::BTreeMap, fs, os::unix::fs::DirBuilderExt, path::PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Create {
    name: String,
    kind: String,
    #[serde(default)]
    source: String,
    value: Option<String>,
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key
            .bytes()
            .enumerate()
            .all(|(i, b)| b == b'_' || b.is_ascii_uppercase() || i > 0 && b.is_ascii_digit())
}

pub(super) struct Resolved {
    pub name: String,
    pub path: String,
    pub use_target: Option<String>,
}

fn write_secret(path: &std::path::Path, value: &str) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path.join("value"))?;
    file.write_all(value.as_bytes())?;
    file.sync_all()
}

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS resources(
 id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE COLLATE NOCASE NOT NULL,
 kind TEXT NOT NULL, source TEXT NOT NULL, path TEXT UNIQUE NOT NULL);",
    )
    .map_err(|_| ERR)
}

fn real_directory(path: &std::path::Path) -> bool {
    path.is_absolute()
        && path.parent().is_some()
        && path.is_dir()
        && path.canonicalize().is_ok_and(|p| p == path)
}

fn roots() -> BTreeMap<String, PathBuf> {
    let paths = std::env::var_os("TEAM_RESOURCE_ROOTS").unwrap_or_default();
    let mut map = BTreeMap::new();
    for path in std::env::split_paths(&paths).filter(|p| real_directory(p)) {
        let Some(alias) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        map.entry(alias.to_owned())
            .and_modify(|p| *p = None)
            .or_insert(Some(path));
    }
    #[cfg(test)]
    map.insert("fixture".to_owned(), Some(managed_root().unwrap()));
    map.into_iter()
        .filter_map(|(name, path)| Some((name, path?)))
        .collect()
}

fn skill_target(source: &str) -> String {
    format!("/skills/{}", source.rsplit('/').next().unwrap_or_default())
}

fn skill(source: &str) -> Result<PathBuf> {
    let path = external(&roots(), source)?;
    let name = source.rsplit('/').next().ok_or(BAD)?;
    if !source.contains('/')
        || name.starts_with('.')
        || !path
            .join("SKILL.md")
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
    {
        return Err(BAD);
    }
    Ok(path)
}

fn external(roots: &BTreeMap<String, PathBuf>, source: &str) -> Result<PathBuf> {
    let mut parts = source.split('/');
    let mut path = roots.get(parts.next().ok_or(BAD)?).ok_or(BAD)?.clone();
    for part in parts {
        if matches!(part, "" | "." | "..") || part.chars().any(char::is_control) {
            return Err(BAD);
        }
        path.push(part);
    }
    if !real_directory(&path) {
        return Err(BAD);
    }
    Ok(path)
}

#[cfg(test)]
pub(super) fn managed_root() -> Result<PathBuf> {
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    thread_local! {
        static ROOT: Scratch = {
            let path=std::env::temp_dir().join(format!("spaces-{}-{:?}",std::process::id(),std::thread::current().id()));
            fs::create_dir(&path).unwrap();
            Scratch(path)
        };
    }
    Ok(ROOT.with(|s| s.0.clone()))
}

#[cfg(not(test))]
pub(super) fn managed_root() -> Result<PathBuf> {
    let root = std::env::var_os("TEAM_MOUNT_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/srv/agent-team/resources/managed"));
    if !real_directory(&root) {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    }
    Ok(root)
}

// Recheck registration on use. Neither an alias change nor a replacement
// symlink may redirect an existing grant to another host directory.
pub(super) fn resolve(db: &Connection, id: i64) -> Result<Resolved> {
    let (name, kind, source, path): (String, String, String, String) = db
        .query_row(
            "SELECT name,kind,source,path FROM resources WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|_| ERR)?
        .ok_or(BAD)?;
    let expected = match kind.as_str() {
        "directory" => external(&roots(), &source)?,
        "skill" => skill(&source)?,
        "managed" | "secret" => managed_root()?.join(id.to_string()),
        _ => return Err(ERR),
    };
    if expected.to_str() != Some(path.as_str()) || !real_directory(&expected) {
        return Err(CONFLICT);
    }
    let use_target = if kind == "secret" {
        if !valid_key(&source)
            || !expected
                .join("value")
                .symlink_metadata()
                .is_ok_and(|s| s.is_file())
        {
            return Err(CONFLICT);
        }
        Some(bindings::secret_target(&source))
    } else if kind == "skill" {
        Some(skill_target(&source))
    } else {
        None
    };
    Ok(Resolved {
        name,
        path,
        use_target,
    })
}

pub(super) fn snapshot(db: &Connection, state: &mut Value) -> Result<()> {
    let mut stmt = db
        .prepare("SELECT id,name,kind,source FROM resources ORDER BY id")
        .map_err(|_| ERR)?;
    let rows = stmt
        .query_map([], |r| {
            let id = r.get::<_, i64>(0)?;
            let kind = r.get::<_, String>(2)?;
            let source = r.get::<_, String>(3)?;
            let target = if kind == "secret" {
                bindings::secret_target(&source)
            } else if kind == "skill" {
                skill_target(&source)
            } else {
                bindings::target(id)
            };
            Ok(json!({
                "id": id,
                "name": r.get::<_, String>(1)?,
                "kind": kind,
                "source": source,
                "target": target
            }))
        })
        .map_err(|_| ERR)?;
    state["resources"] = Value::Array(rows.collect::<rusqlite::Result<_>>().map_err(|_| ERR)?);
    state["roots"] = json!(roots().into_keys().collect::<Vec<_>>());
    Ok(())
}

pub(super) async fn create(State(app): State<App>, Json(input): Json<Create>) -> Result<Json<i64>> {
    let mut db = app.db.lock().map_err(|_| ERR)?;
    register(&mut db, input).map(Json)
}

fn register(db: &mut Connection, input: Create) -> Result<i64> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(BAD);
    }
    let valid = match (input.kind.as_str(), input.value.as_deref()) {
        ("secret", Some(value)) => {
            valid_key(&input.source) && !value.is_empty() && !value.contains('\0')
        }
        ("managed", None) => input.source.is_empty(),
        ("directory" | "skill", None) => true,
        _ => false,
    };
    if !valid {
        return Err(BAD);
    }
    let tx = db.transaction().map_err(|_| ERR)?;
    tx.execute(
        "INSERT INTO resources(name,kind,source,path) VALUES(?,?,?,'')",
        params![name, input.kind, input.source],
    )
    .map_err(|_| CONFLICT)?;
    let id = tx.last_insert_rowid();
    let path = match input.kind.as_str() {
        "secret" | "managed" => managed_root()?.join(id.to_string()),
        "directory" => external(&roots(), &input.source)?,
        "skill" => skill(&input.source)?,
        _ => return Err(BAD),
    };
    // A writable parent would bypass a read-only child grant.
    {
        let mut stmt = tx
            .prepare("SELECT path FROM resources WHERE id<>?")
            .map_err(|_| ERR)?;
        for row in stmt
            .query_map([id], |r| r.get::<_, String>(0))
            .map_err(|_| ERR)?
        {
            let existing = PathBuf::from(row.map_err(|_| ERR)?);
            if path.starts_with(&existing) || existing.starts_with(&path) {
                return Err(CONFLICT);
            }
        }
    }
    tx.execute(
        "UPDATE resources SET path=? WHERE id=?",
        params![path.to_str().ok_or(BAD)?, id],
    )
    .map_err(|_| ERR)?;
    if matches!(input.kind.as_str(), "managed" | "secret") {
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|_| ERR)?;
        if input
            .value
            .as_ref()
            .is_some_and(|s| write_secret(&path, s).is_err())
            || tx.commit().is_err()
        {
            if input.kind == "secret" {
                let _ = fs::remove_file(path.join("value"));
            }
            // The SQL transaction rolls back, so this id may be used again.
            let _ = fs::remove_dir(&path);
            return Err(ERR);
        }
    } else {
        tx.commit().map_err(|_| ERR)?;
    }
    Ok(id)
}

pub(super) fn default_config(db: &Connection, harness: &str) -> Result<Option<i64>> {
    let Ok(source) = std::env::var(format!("TEAM_{}_CONFIG", harness.to_ascii_uppercase())) else {
        return Ok(None);
    };
    db.query_row(
        "SELECT id FROM resources WHERE kind='directory' AND source=?",
        [source],
        |r| r.get(0),
    )
    .optional()
    .map_err(|_| ERR)
}

pub(super) fn seed(db: &mut Connection) -> Result<()> {
    for harness in ["pi", "dsh", "codex", "mcode"] {
        if let Ok(source) = std::env::var(format!("TEAM_{}_CONFIG", harness.to_ascii_uppercase()))
            && default_config(db, harness)?.is_none()
        {
            register(
                db,
                Create {
                    name: format!("{harness} · 原生配置"),
                    kind: "directory".into(),
                    source,
                    value: None,
                },
            )?;
        }
    }
    Ok(())
}

fn unregister(db: &Connection, id: i64) -> Result<StatusCode> {
    let assigned: bool = db
        .query_row(
            "SELECT EXISTS(
            SELECT 1 FROM staff WHERE json_extract(body,'$.config_dir')=?1
            UNION ALL SELECT 1 FROM staff s,json_each(s.body,'$.resources') g
                WHERE json_extract(g.value,'$.id')=?1
            UNION ALL SELECT 1 FROM rooms r,json_each(r.body,'$.resources') g
                WHERE json_extract(g.value,'$.id')=?1
            UNION ALL SELECT 1 FROM tasks t,json_each(t.body,'$.input.resources') g
                WHERE json_extract(g.value,'$.id')=?1 AND json_extract(t.body,'$.stage')!='done'
        )",
            [id],
            |r| r.get(0),
        )
        .map_err(|_| ERR)?;
    if assigned {
        return Err(CONFLICT);
    }
    let secret: bool = db
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM resources WHERE id=? AND kind='secret')",
            [id],
            |row| row.get(0),
        )
        .map_err(|_| ERR)?;
    if secret {
        let dir = managed_root()?.join(id.to_string());
        if !real_directory(&dir) {
            return Err(CONFLICT);
        }
        fs::remove_file(dir.join("value")).map_err(|_| ERR)?;
        fs::remove_dir(dir).map_err(|_| ERR)?;
    }
    if db
        .execute("DELETE FROM resources WHERE id=?", [id])
        .map_err(|_| ERR)?
        == 0
    {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(StatusCode::NO_CONTENT)
}
pub(super) async fn remove(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode> {
    let db = app.db.lock().map_err(|_| ERR)?;
    unregister(&db, id)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_sources_require_real_subdirectories_and_never_follow_links() {
        let root = std::env::temp_dir().join(format!("team-resource-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        fs::create_dir(root.join("project")).unwrap();
        std::os::unix::fs::symlink("/etc", root.join("escape")).unwrap();
        let allowed = BTreeMap::from([("files".to_owned(), root.clone())]);
        assert_eq!(
            external(&allowed, "files/project").unwrap(),
            root.join("project")
        );
        for name in [
            "files/../",
            "files/escape",
            "files//etc",
            "/etc",
            "unknown",
            "files/.",
        ] {
            assert_eq!(external(&allowed, name), Err(BAD), "{name}");
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn skill_is_a_read_only_grant_with_no_prompt_or_config_access() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        let dir = managed_root().unwrap().join("demo");
        fs::create_dir(&dir).unwrap();
        let input = || Create {
            name: "Demo".into(),
            kind: "skill".into(),
            source: "fixture/demo".into(),
            value: None,
        };
        assert_eq!(register(&mut db, input()), Err(BAD));
        fs::write(
            dir.join("SKILL.md"),
            "---\nname: demo\ndescription: Test\n---\nHello",
        )
        .unwrap();
        let id = register(&mut db, input()).unwrap();
        let grant =
            |mode| serde_json::from_value::<Vec<Grant>>(json!([{"id":id,"mode":mode}])).unwrap();
        let mut ctx = Conversation::default();
        for mode in ["shared", "readonly"] {
            assert!(bindings::validate(&db, &grant(mode), None).is_err())
        }
        assert!(bindings::validate(&db, &grant("use"), Some(id)).is_err());
        assert!(bindings::config(&db, &mut ctx, Some(id), "pi").is_err());
        for _ in 0..2 {
            bindings::merge(&db, &mut ctx, &grant("use"), None).unwrap();
        }
        assert!(ctx.settings.instructions.is_empty());
        let mounts = &ctx.settings.workspace.mounts;
        assert_eq!(mounts.len(), 1);
        assert_eq!(mounts[0].target, "/skills/demo");
        assert!(mounts[0].readonly);
        fs::remove_file(dir.join("SKILL.md")).unwrap();
        assert!(resolve(&db, id).is_err());
    }
    #[test]
    fn cannot_unregister_an_assigned_resource() {
        let db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        db.execute_batch(
            r#"CREATE TABLE tasks(body TEXT);
 CREATE TABLE staff(body TEXT);
 CREATE TABLE rooms(body TEXT);
 INSERT INTO resources(name,kind,source,path) VALUES('Docs','managed','','/tmp/unused');
 INSERT INTO rooms VALUES('{"resources":[{"id":1,"mode":"readonly"}]}')"#,
        )
        .unwrap();
        assert_eq!(unregister(&db, 1), Err(CONFLICT));
        db.execute("DELETE FROM rooms", []).unwrap();
        db.execute("INSERT INTO staff VALUES('{\"config_dir\":1}')", [])
            .unwrap();
        assert_eq!(unregister(&db, 1), Err(CONFLICT));
        db.execute("DELETE FROM staff", []).unwrap();
        assert_eq!(unregister(&db, 1), Ok(StatusCode::NO_CONTENT));
        assert_eq!(unregister(&db, 1), Err(StatusCode::NOT_FOUND));
    }
}

#[cfg(test)]
mod secret_tests {
    use super::*;

    #[test]
    fn credentials_are_file_only_and_cannot_be_granted_as_directories() {
        let mut db = Connection::open_in_memory().unwrap();
        init(&db).unwrap();
        db.execute_batch("CREATE TABLE tasks(body TEXT);CREATE TABLE rooms(body TEXT);CREATE TABLE staff(body TEXT);").unwrap();
        let secret = |key: &str| Create {
            kind: "secret".into(),
            name: "API".into(),
            source: key.into(),
            value: Some("dummy-marker".into()),
        };
        for key in ["", "a", "DEV/API", "0KEY", "../KEY"] {
            assert_eq!(register(&mut db, secret(key)), Err(BAD));
        }
        let id = register(&mut db, secret("GH_TOKEN")).unwrap();
        let mut state = json!({});
        snapshot(&db, &mut state).unwrap();
        assert!(!state.to_string().contains("dummy-marker"));
        assert_eq!(state["resources"][0]["target"], "/run/secrets/GH_TOKEN");
        let value = managed_root().unwrap().join(id.to_string()).join("value");
        assert_eq!(fs::read_to_string(&value).unwrap(), "dummy-marker");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&value).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let grants =
            |mode| serde_json::from_value::<Vec<Grant>>(json!([{"id":id,"mode":mode}])).unwrap();
        assert!(bindings::validate(&db, &grants("shared"), None).is_err());
        assert!(bindings::validate(&db, &grants("readonly"), None).is_err());
        assert!(bindings::validate(&db, &grants("use"), Some(id)).is_err());
        let mut ctx = Conversation::default();
        for _ in 0..2 {
            bindings::merge(&db, &mut ctx, &grants("use"), None).unwrap();
        }
        assert_eq!(ctx.settings.workspace.mounts.len(), 1);
        assert_eq!(
            ctx.settings.workspace.mounts[0].target,
            "/run/secrets/GH_TOKEN"
        );
        assert!(ctx.settings.workspace.mounts[0].readonly);
        assert!(!json!(ctx).to_string().contains("dummy-marker"));
        assert_eq!(unregister(&db, id), Ok(StatusCode::NO_CONTENT));
        assert!(!value.exists());
    }
}
