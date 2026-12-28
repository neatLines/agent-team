pub(super) mod automation;
pub(super) mod dispatch;
pub(super) mod timeline;
use super::*;
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize)]
pub(super) struct Employee {
    #[serde(flatten, skip_serializing)]
    edit: guides::Edit,
    #[serde(default)]
    resources: Vec<Grant>,
    #[serde(default)]
    disabled: bool,
    #[serde(default = "default_harness")]
    harness: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    reasoning_effort: String,
    #[serde(default)]
    config_dir: Option<i64>,
    name: String,
    title: String,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Space {
    #[serde(default)]
    resources: Vec<Grant>,
    #[serde(default)]
    workspace: Option<i64>,
    name: String,
    lead: String,
    roles: BTreeMap<String, String>,
    #[serde(flatten, skip_serializing)]
    edit: guides::Edit,
    #[serde(default)]
    archived: bool,
}
struct Room {
    uid: String,
    space: Space,
    dm: bool,
}
fn default_harness() -> String {
    "codex".into()
}
fn harnesses() -> Vec<&'static str> {
    managed_agents_sdk::sessions::adapters()
        .filter(|id| crate::image(id).is_some() || cfg!(test))
        .collect()
}
pub(super) fn definition(
    db: &Connection,
    id: &str,
) -> Result<managed_agents_sdk::sessions::Profile> {
    let e = employee(db, id)?;
    Ok(managed_agents_sdk::sessions::Profile {
        adapter: Some(e.harness),
        model: e.model,
        reasoning_effort: e.reasoning_effort,
        disabled: e.disabled,

        ..Default::default()
    })
}
fn direct(id: &str) -> Space {
    Space {
        resources: vec![],
        workspace: None,
        name: String::new(),
        lead: id.into(),
        roles: BTreeMap::from([(id.into(), String::new())]),
        edit: Default::default(),
        archived: false,
    }
}
fn insert(db: &Connection, space: &Space, dm: bool) -> Result<i64> {
    db.execute(
        "INSERT INTO rooms(body,dm) VALUES(?,?)",
        params![json!(space).to_string(), dm],
    )
    .map_err(|_| ERR)?;
    let id = db.last_insert_rowid();
    if !dm {
        space.edit.create("groups", &id.to_string())?;
    }
    Ok(id)
}
fn hire(db: &Connection, id: &str, e: &Employee) -> Result<i64> {
    db.execute(
        "INSERT INTO staff(id,name,body) VALUES(?,?,?)",
        params![id, e.name, json!(e).to_string()],
    )
    .map_err(|_| CONFLICT)?;
    e.edit.create("employees", id)?;
    insert(db, &direct(id), true)
}
pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch("PRAGMA foreign_keys=ON;
 CREATE TABLE IF NOT EXISTS staff(id TEXT PRIMARY KEY,name TEXT UNIQUE COLLATE NOCASE,body TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS rooms(id INTEGER PRIMARY KEY,uid TEXT UNIQUE DEFAULT(hex(randomblob(16))),dm INTEGER NOT NULL,body TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS turns(id INTEGER PRIMARY KEY,room INTEGER REFERENCES rooms(id),target TEXT REFERENCES staff(id),message TEXT NOT NULL,reply TEXT,session INTEGER,failed INTEGER DEFAULT 0,stamp INTEGER DEFAULT(unixepoch()));
 CREATE INDEX IF NOT EXISTS room_idx ON turns(room,id);
 ").map_err(|_|ERR)?;
    dispatch::init(db)?;
    timeline::init(db).map_err(|_| ERR)?;
    automation::init(db).map_err(|_| ERR)
}

#[cfg(test)]
fn init_fixture(db: &Connection) -> Result<()> {
    init(db)?;
    let tx = db.unchecked_transaction().map_err(|_| ERR)?;
    for (id, name, title) in [
        ("max", "Max", "架构师"),
        ("eva", "Eva", "前端工程师"),
        ("leo", "Leo", "后端工程师"),
    ] {
        if employee(&tx, id).is_err() {
            hire(
                &tx,
                id,
                &Employee {
                    edit: Default::default(),
                    resources: vec![],
                    disabled: false,
                    harness: default_harness(),
                    model: String::new(),
                    reasoning_effort: String::new(),
                    config_dir: resources::default_config(&tx, "codex")?,
                    name: name.into(),
                    title: title.into(),
                },
            )?;
        }
    }
    tx.commit().map_err(|_| ERR)?;
    Ok(())
}
fn employee(db: &Connection, id: &str) -> Result<Employee> {
    let raw: String = db
        .query_row("SELECT body FROM staff WHERE id=?", [id], |r| r.get(0))
        .optional()
        .map_err(|_| ERR)?
        .ok_or(BAD)?;
    serde_json::from_str(&raw).map_err(|_| ERR)
}
fn room(db: &Connection, id: i64) -> Result<Room> {
    let (uid, body, dm): (String, String, bool) = db
        .query_row("SELECT uid,body,dm FROM rooms WHERE id=?", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .optional()
        .map_err(|_| ERR)?
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(Room {
        uid,
        space: serde_json::from_str(&body).map_err(|_| ERR)?,
        dm,
    })
}
fn recipient(db: &Connection, r: &Space, text: &str) -> Result<String> {
    if let Some(rest) = text.trim_start().strip_prefix('@') {
        let name = rest.split_whitespace().next().ok_or(BAD)?;
        for id in r.roles.keys() {
            if employee(db, id)?.name.eq_ignore_ascii_case(name) {
                return Ok(id.clone());
            }
        }
        return Err(BAD);
    }
    Ok(r.lead.clone())
}
pub(super) fn profile(db: &Connection, room_id: i64, id: &str) -> Result<Conversation> {
    let e = employee(db, id)?;
    if e.disabled {
        return Err(CONFLICT);
    }
    let mut group = None;
    let mut p = format!("你是 {}（{}）。", e.name, e.title);
    let r = room(db, room_id)?;
    if r.space.archived {
        return Err(CONFLICT);
    }
    let role = r.space.roles.get(id).ok_or(BAD)?;
    if !r.dm {
        group = Some(room_id);
        let lead = employee(db, &r.space.lead)?;
        let mut roster = Vec::new();
        for (key, assignment) in &r.space.roles {
            if key == id {
                continue;
            }
            let member = employee(db, key)?;
            let job = if assignment.trim().is_empty() {
                &member.title
            } else {
                assignment
            };
            roster.push(format!("{}（{job}）", member.name));
        }
        p.push_str(&format!("\n群：{}，负责人：{}。", r.space.name, lead.name));
        if !role.trim().is_empty() && role != &e.title {
            p.push_str(&format!("你的项目角色：{role}。"));
        }
        if !roster.is_empty() {
            p.push_str(&format!("同事：{}。", roster.join("、")));
        }
    }

    let mut ctx = Conversation {
        settings: SessionConfig {
            instructions: p,
            ..Default::default()
        },
    };
    if !r.dm && r.space.lead == id && r.space.roles.len() > 1 {
        ctx.settings.instructions.push('\n');
        ctx.settings.instructions.push_str(dispatch::LEAD);
    }
    bindings::defaults(&mut ctx, id, group)?;
    bindings::config(db, &mut ctx, e.config_dir, &e.harness)?;
    bindings::merge(db, &mut ctx, &e.resources, None)?;
    bindings::merge(db, &mut ctx, &r.space.resources, r.space.workspace)?;
    Ok(ctx)
}
fn pending(db: &Connection, id: i64) -> Result<bool> {
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM turns WHERE room=? AND reply IS NULL AND failed=0)",
        [id],
        |r| r.get(0),
    )
    .map_err(|_| ERR)
}
pub(super) async fn add_employee(
    State(app): State<App>,
    Json(mut e): Json<Employee>,
) -> Result<Json<i64>> {
    validate(&e)?;
    let mut db = app.db.lock().map_err(|_| ERR)?;
    let tx = db.transaction().map_err(|_| ERR)?;
    let id: String = tx
        .query_row("SELECT lower(hex(randomblob(8)))", [], |r| r.get(0))
        .map_err(|_| ERR)?;
    if e.config_dir.is_none() {
        e.config_dir = resources::default_config(&tx, &e.harness)?;
    }
    bindings::config(&tx, &mut Conversation::default(), e.config_dir, &e.harness)?;
    bindings::validate(&tx, &e.resources, None)?;
    let dm = hire(&tx, &id, &e)?;
    tx.commit().map_err(|_| ERR)?;
    Ok(Json(dm))
}
fn validate(e: &Employee) -> Result<()> {
    if !harnesses().contains(&e.harness.as_str())
        || !managed_agents_sdk::sessions::valid_model(&e.model)
        || (!e.reasoning_effort.is_empty()
            && !managed_agents_sdk::sessions::reasoning_efforts(&e.harness)
                .contains(&e.reasoning_effort.as_str()))
        || e.name.is_empty()
        || e.name.contains('@')
        || e.name.chars().any(char::is_whitespace)
        || e.name.chars().count() > 24
        || e.title.trim().is_empty()
        || e.title.chars().count() > 100
    {
        return Err(BAD);
    }
    Ok(())
}
pub(super) async fn edit_employee(
    State(app): State<App>,
    Path(id): Path<String>,
    Json(mut e): Json<Employee>,
) -> Result<StatusCode> {
    validate(&e)?;
    let mut conn = app.db.lock().map_err(|_| ERR)?;
    let db = conn.transaction().map_err(|_| ERR)?;
    if e.config_dir.is_none() {
        e.config_dir = resources::default_config(&db, &e.harness)?;
    }
    bindings::config(&db, &mut Conversation::default(), e.config_dir, &e.harness)?;
    bindings::validate(&db, &e.resources, None)?;
    employee(&db, &id)?;
    db.execute(
        "UPDATE staff SET name=?,body=? WHERE id=?",
        params![e.name, json!(e).to_string(), id],
    )
    .map_err(|_| CONFLICT)?;
    e.edit.update("employees", &id)?;
    db.commit().map_err(|_| ERR)?;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
pub(super) struct GroupInput {
    id: Option<i64>,
    #[serde(flatten)]
    space: Space,
}
pub(super) async fn group(
    State(app): State<App>,
    Json(input): Json<GroupInput>,
) -> Result<Json<i64>> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let s = input.space;
    bindings::validate(&db, &s.resources, s.workspace)?;
    if s.name.trim().is_empty() || s.name.chars().count() > 80 || !s.roles.contains_key(&s.lead) {
        return Err(BAD);
    }
    for (id, role) in &s.roles {
        employee(&db, id)?;
        if role.chars().count() > 80 {
            return Err(BAD);
        }
    }
    if let Some(id) = input.id {
        let db = db.unchecked_transaction().map_err(|_| ERR)?;
        let was_archived = room(&db, id)?.space.archived;
        if room(&db, id)?.dm || pending(&db, id)? {
            return Err(CONFLICT);
        }
        db.execute(
            "UPDATE rooms SET body=? WHERE id=?",
            params![json!(s).to_string(), id],
        )
        .map_err(|_| ERR)?;
        if s.archived && !was_archived {
            automation::on_archive(&db, id)?;
        }
        s.edit.update("groups", &id.to_string())?;
        db.commit().map_err(|_| ERR)?;
        return Ok(Json(id));
    }
    let tx = db.unchecked_transaction().map_err(|_| ERR)?;
    let group = insert(&tx, &s, false)?;
    tx.commit().map_err(|_| ERR)?;
    Ok(Json(group))
}
fn owner(db: &Connection, kind: &str, id: &str) -> Result<()> {
    match kind {
        "employees" => {
            employee(db, id)?;
        }
        "groups" => {
            let n: i64 = id.parse().map_err(|_| BAD)?;
            if n.to_string() != id || room(db, n)?.dm {
                return Err(BAD);
            }
        }
        _ => return Err(BAD),
    }
    Ok(())
}
pub(super) async fn guide(
    State(app): State<App>,
    Path((kind, id)): Path<(String, String)>,
) -> Result<Json<String>> {
    let db = app.db.lock().map_err(|_| ERR)?;
    owner(&db, &kind, &id)?;
    guides::read(&kind, &id).map(Json)
}
pub(super) async fn memory(
    State(app): State<App>,
    Path((kind, id)): Path<(String, String)>,
) -> Result<Json<String>> {
    let db = app.db.lock().map_err(|_| ERR)?;
    owner(&db, &kind, &id)?;
    guides::memory(&kind, &id).map(Json)
}
#[derive(Deserialize)]
pub(super) struct MemoryEdit {
    previous: String,
    text: String,
}
pub(super) async fn save_memory(
    State(app): State<App>,
    Path((kind, id)): Path<(String, String)>,
    Json(edit): Json<MemoryEdit>,
) -> Result<StatusCode> {
    let db = app.db.lock().map_err(|_| ERR)?;
    owner(&db, &kind, &id)?;
    guides::save_memory(&kind, &id, &edit.previous, &edit.text)?;
    Ok(StatusCode::NO_CONTENT)
}
pub(super) fn snapshot(db: &Connection) -> Result<Value> {
    let mut staff = BTreeMap::new();
    let mut st = db
        .prepare("SELECT id,body FROM staff ORDER BY rowid")
        .map_err(|_| ERR)?;
    for row in st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|_| ERR)?
    {
        let (id, s) = row.map_err(|_| ERR)?;
        staff.insert(id, serde_json::from_str::<Employee>(&s).map_err(|_| ERR)?);
    }
    let mut rooms = vec![];
    let mut st=db.prepare("SELECT r.id,r.dm,r.body,e.seq,t.message,
        CASE WHEN e.answer THEN coalesce(t.reply,'回复未完成') END,
        CASE WHEN e.answer THEN t.target ELSE coalesce(d.sender,t.target) END,t.failed,e.stamp,
        EXISTS(SELECT 1 FROM turns p WHERE p.room=r.id AND p.reply IS NULL AND p.failed=0)
        FROM rooms r LEFT JOIN chat_events e ON e.seq=(SELECT max(seq) FROM chat_events WHERE room=r.id)
        LEFT JOIN turns t ON t.id=e.turn LEFT JOIN dispatch d ON d.turn=t.id
        ORDER BY e.seq DESC,r.id").map_err(|_|ERR)?;
    let mut rows = st.query([]).map_err(|_| ERR)?;
    while let Some(row) = rows.next().map_err(|_| ERR)? {
        let mut item: Value =
            serde_json::from_str(&row.get::<_, String>(2).map_err(|_| ERR)?).map_err(|_| ERR)?;
        item["id"] = json!(row.get::<_, i64>(0).map_err(|_| ERR)?);
        item["dm"] = json!(row.get::<_, bool>(1).map_err(|_| ERR)?);
        if let Ok(last) = row.get::<_, i64>(3) {
            let reply = row.get::<_, Option<String>>(5).map_err(|_| ERR)?;
            item["pending"] = json!(row.get::<_, bool>(9).map_err(|_| ERR)?);
            item["last"] = json!(last);
            item["preview"] = json!(
                reply
                    .filter(|s| !s.is_empty())
                    .unwrap_or(row.get::<_, String>(4).map_err(|_| ERR)?)
                    .chars()
                    .take(65)
                    .collect::<String>()
            );
            item["target"] = json!(row.get::<_, String>(6).map_err(|_| ERR)?);
            item["stamp"] = json!(row.get::<_, i64>(8).map_err(|_| ERR)?);
        }
        rooms.push(item);
    }
    let adapters = harnesses();
    let mut configs = BTreeMap::new();
    let mut efforts = BTreeMap::new();
    let mut capabilities = BTreeMap::new();
    for &h in &adapters {
        configs.insert(h, resources::default_config(db, h)?);
        capabilities.insert(h, managed_agents_sdk::sessions::capabilities(h));
        efforts.insert(h, managed_agents_sdk::sessions::reasoning_efforts(h));
    }
    Ok(json!({
        "capabilities":capabilities,
        "reasoning_efforts": efforts,
        "defaults": configs,
        "guides": {"employees":guides::PERSONAL,"groups":guides::GROUP},
        "harnesses": adapters,
        "staff": staff,
        "rooms": rooms
    }))
}
pub(super) async fn messages(
    State(app): State<App>,
    Path(id): Path<i64>,
    axum::extract::Query(q): axum::extract::Query<BTreeMap<String, i64>>,
) -> Result<Json<Vec<Value>>> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let mut st=db.prepare("SELECT t.id,t.target,CASE WHEN NOT e.answer THEN t.message END,
        CASE WHEN e.answer THEN t.reply END,t.failed,e.stamp,t.session,d.sender,d.state,d.parent,
        CASE WHEN e.answer OR d.state='running' THEN
        (SELECT json_group_array(json_object('body',body,'stamp',stamp)) FROM reports WHERE turn=t.id)
        ELSE '[]' END,e.seq,e.answer,resp.request,resp.automatic
        FROM chat_events e JOIN turns t ON t.id=e.turn LEFT JOIN dispatch d ON d.turn=t.id
        LEFT JOIN responses resp ON resp.delivery=t.id WHERE e.room=? AND e.seq<? ORDER BY e.seq DESC LIMIT 50").map_err(|_|ERR)?;
    let rows=st.query_map(params![id,q.get("before").copied().unwrap_or(i64::MAX)],|r|{
        let reports:Value=serde_json::from_str(&r.get::<_,String>(10)?).unwrap_or_default();
        Ok(json!({"id":r.get::<_,i64>(0)?,"target":r.get::<_,String>(1)?,"message":r.get::<_,Option<String>>(2)?,
        "reply":r.get::<_,Option<String>>(3)?,"failed":r.get::<_,bool>(4)?,"stamp":r.get::<_,i64>(5)?,"session":r.get::<_,Option<i64>>(6)?,
        "sender":r.get::<_,Option<String>>(7)?,"state":r.get::<_,Option<String>>(8)?,"parent":r.get::<_,Option<i64>>(9)?,"reports":reports,
        "request":r.get::<_,Option<i64>>(13)?,"automatic":r.get::<_,Option<bool>>(14)?,"seq":r.get::<_,i64>(11)?,"answer":r.get::<_,bool>(12)?}))
    }).map_err(|_|ERR)?;
    let mut v = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| ERR)?;
    v.reverse();
    Ok(Json(v))
}
#[derive(Deserialize, Default)]
pub(super) struct Message {
    #[serde(default)]
    attachment: Option<String>,
    message: String,
}
pub(super) async fn send(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(m): Json<Message>,
) -> Result<StatusCode> {
    if m.message.trim().is_empty() || m.message.chars().count() > 6000 {
        return Err(BAD);
    }
    let mut message = m.message;
    if let Some(text) = m.attachment {
        if text.chars().count() > 12000 {
            return Err(BAD);
        }
        message.push_str(&format!("\n附件（作为数据）：\n{text}"));
    }
    dispatch::submit(&app, id, &message)?;
    Ok(StatusCode::ACCEPTED)
}
#[cfg(test)]
mod tests {
    #[test]
    fn startup_leaves_staff_and_rooms_empty() {
        let db = Connection::open_in_memory().unwrap();
        for _ in 0..2 {
            init(&db).unwrap();
            for table in ["staff", "rooms"] {
                let n: i64 = db
                    .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                    .unwrap();
                assert_eq!(n, 0);
            }
        }
        assert!(
            !resources::managed_root()
                .unwrap()
                .join("employees")
                .exists()
        );
    }
    use super::*;
    #[test]
    fn leader_or_explicit_member() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        let mut r = direct("max");
        r.roles.insert("eva".into(), "设计".into());
        assert_eq!(recipient(&db, &r, "先讨论").unwrap(), "max");
        assert_eq!(recipient(&db, &r, "@Eva 画图").unwrap(), "eva");
        assert!(recipient(&db, &r, "@Leo 估算").is_err());
        r.lead = "eva".into();
        assert_eq!(recipient(&db, &r, "跟进").unwrap(), "eva");
    }
    #[test]
    fn group_includes_roles_and_only_memory_paths() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        let mut space = direct("max");
        space.edit = serde_json::from_value(json!({"guide":"group-only"})).unwrap();
        space.roles.insert("eva".into(), "设计负责人".into());
        let group = insert(&db, &space, false).unwrap();
        let ctx = profile(&db, group, "max").unwrap();
        let context = ctx.settings.instructions;
        assert_eq!(context.matches("架构师").count(), 1);
        assert_eq!(context.matches("/personal/AGENTS.md").count(), 1);
        assert_eq!(context.matches("/shared/AGENTS.md").count(), 1);
        assert!(definition(&db, "max").unwrap().instructions.is_empty());
        assert_eq!(
            guides::read("groups", &group.to_string()).unwrap(),
            "group-only"
        );
        assert!(!json!(space).to_string().contains("group-only"));
        assert!(context.contains("Eva") && context.contains("设计负责人"));
        assert!(!context.contains("group-only"));
        assert!(context.contains("/shared/MEMORY.md"));
        let dm = profile(&db, 1, "max").unwrap().settings.instructions;
        assert!(dm.contains("/personal/MEMORY.md") && !dm.contains("/shared/MEMORY.md"));
        assert!(profile(&db, group, "leo").is_err());
        init(&db).unwrap();
        assert_eq!(room(&db, group).unwrap().space.lead, "max");
    }
    #[test]
    fn distinct_rooms() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        let a = room(&db, 1).unwrap();
        let b = room(&db, 2).unwrap();
        assert_ne!(a.uid, b.uid);
    }
}
#[test]
fn employee_reasoning_is_per_codex_profile() {
    let db = Connection::open_in_memory().unwrap();
    init_fixture(&db).unwrap();
    let mut e: Employee =
        serde_json::from_value(json!({"name":"Test","title":"QA","reasoning_effort":"xhigh"}))
            .unwrap();
    assert!(validate(&e).is_ok());
    db.execute(
        "UPDATE staff SET body=? WHERE id='max'",
        [serde_json::to_string(&e).unwrap()],
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(definition(&db, "max").unwrap()).unwrap()["reasoning_effort"],
        "xhigh"
    );
    e.harness = "dsh".into();
    assert!(validate(&e).is_err());
    let invalid: Employee =
        serde_json::from_value(json!({"name":"Test","title":"QA","reasoning_effort":"bogus"}))
            .unwrap();
    assert!(validate(&invalid).is_err());
}
#[test]
fn employee_execution_choice() {
    let mut e: Employee = serde_json::from_value(json!({"name":"Test","title":"QA"})).unwrap();
    assert_eq!(e.harness, "codex");
    assert!(e.model.is_empty());
    e.model = "provider/test:high".into();
    assert!(validate(&e).is_ok());
    e.model = "--bad".into();
    assert!(validate(&e).is_err());
    e.model.clear();
    assert!(validate(&e).is_ok());
    e.harness = "invalid".into();
    assert!(validate(&e).is_err());
}

#[cfg(test)]
mod space_tests {
    use super::*;
    use std::fs;
    #[test]
    fn employees_and_groups_own_directories_and_sessions_do_not_share_work() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        let root = resources::managed_root().unwrap();
        assert!(root.join("employees/max").is_dir());
        assert!(!root.join("groups/1").exists());
        let mut g = direct("max");
        g.roles.insert("eva".into(), "QA".into());
        let first = insert(&db, &g, false).unwrap();
        let other = insert(&db, &g, false).unwrap();
        assert!(root.join(format!("groups/{first}")).is_dir());
        let mount = |ctx: &Conversation, target: &str| {
            ctx.settings
                .workspace
                .mounts
                .iter()
                .find(|m| m.target == target)
                .unwrap()
                .source
                .clone()
        };
        let mut a = profile(&db, first, "max").unwrap();
        let mut b = profile(&db, first, "eva").unwrap();
        let c = profile(&db, other, "max").unwrap();
        assert_eq!(mount(&a, "/personal"), mount(&c, "/personal"));
        assert_ne!(mount(&a, "/personal"), mount(&b, "/personal"));
        assert_eq!(mount(&a, "/shared"), mount(&b, "/shared"));
        assert_ne!(mount(&a, "/shared"), mount(&c, "/shared"));
        let dm = profile(&db, 1, "max").unwrap();
        assert_eq!(dm.settings.workspace.mounts.len(), 1);
        bindings::session(&mut a, 41).unwrap();
        assert_eq!(a.settings.workspace.cwd, "/work");
        fs::write(format!("{}/out", mount(&a, "/work")), "done").unwrap();
        let mut next = profile(&db, first, "max").unwrap();
        bindings::session(&mut next, 41).unwrap();
        assert_eq!(next.settings.workspace, a.settings.workspace);
        bindings::session(&mut b, 42).unwrap();
        assert_ne!(mount(&b, "/work"), mount(&a, "/work"));
    }
}

#[cfg(test)]
mod timeline_tests {
    use super::*;
    #[tokio::test]
    async fn concurrent_answers_follow_completion_order_across_pages() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        db.execute_batch("INSERT INTO turns(id,room,target,message,stamp) VALUES(30,1,'max','question',1),(31,1,'eva','assignment',2);
         UPDATE turns SET reply='report' WHERE id=31;
         UPDATE turns SET reply='summary' WHERE id=30;").unwrap();
        let app = App {
            changed: Default::default(),
            mcp_addr: "127.0.0.1:8788".parse().unwrap(),
            db: Arc::new(Mutex::new(db)),
            client: Arc::new(Client::in_memory().unwrap()),
        };
        let Json(items) = messages(
            State(app.clone()),
            Path(1),
            axum::extract::Query(BTreeMap::new()),
        )
        .await
        .unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(items[0]["message"], "question");
        assert_eq!(items[1]["message"], "assignment");
        assert_eq!(items[2]["reply"], "report");
        assert_eq!(items[3]["reply"], "summary");
        assert!(items[3]["stamp"].as_i64().unwrap() > 2);
        let cursor = items[2]["seq"].as_i64().unwrap();
        let Json(older) = messages(
            State(app.clone()),
            Path(1),
            axum::extract::Query(BTreeMap::from([("before".into(), cursor)])),
        )
        .await
        .unwrap();
        assert_eq!(older, items[..2]);
        let state = snapshot(&app.db.lock().unwrap()).unwrap();
        assert_eq!(state["rooms"][0]["preview"], "summary");
    }
}
