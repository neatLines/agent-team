pub(super) mod automation;
mod meeting;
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
    config_dir: Option<i64>,
    name: String,
    title: String,
    #[serde(default)]
    note: String,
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
    "pi".into()
}
fn harnesses() -> Vec<&'static str> {
    crate::ADAPTERS
        .into_iter()
        .filter(|id| *id == "pi" || crate::image(id).is_some())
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
 CREATE TABLE IF NOT EXISTS code_updates(turn INTEGER PRIMARY KEY);
 CREATE TABLE IF NOT EXISTS delegates(turn INTEGER,task INTEGER PRIMARY KEY);
 CREATE INDEX IF NOT EXISTS room_idx ON turns(room,id);
 UPDATE turns SET failed=1 WHERE reply IS NULL;").map_err(|_|ERR)?;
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
                    config_dir: resources::default_config(&tx, "pi")?,
                    name: name.into(),
                    title: title.into(),
                    note: String::new(),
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
pub(super) fn history(db: &Connection, id: i64) -> Result<String> {
    let mut st=db.prepare("SELECT t.message,s.name,t.reply FROM turns t JOIN staff s ON t.target=s.id WHERE room=? AND reply IS NOT NULL ORDER BY t.id DESC LIMIT 12").map_err(|_|ERR)?;
    let rows = st
        .query_map([id], |row| {
            Ok(format!(
                "用户：{}
{}：{}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?
            ))
        })
        .map_err(|_| ERR)?;
    let mut lines = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| ERR)?;
    lines.reverse();
    Ok(lines
        .join("\n")
        .chars()
        .rev()
        .take(16000)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect())
}
pub(super) fn profile(db: &Connection, space: Option<i64>, id: &str) -> Result<Conversation> {
    let mut memory = Vec::new();
    let e = employee(db, id)?;
    if e.disabled {
        return Err(CONFLICT);
    }
    let mut group = None;
    let mut scope = None;
    let mut p = format!("你是 {}（{}）。", e.name, e.title);
    if let Some(room_id) = space {
        let r = room(db, room_id)?;
        if r.space.archived {
            return Err(CONFLICT);
        }
        scope = Some((r.space.resources, r.space.workspace));
        let role = r.space.roles.get(id).ok_or(BAD)?;
        if r.dm {
            memory.push(e.note);
        } else {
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
        memory.retain(|value| !value.is_empty());
    }
    let mut ctx = Conversation {
        settings: SessionConfig {
            instructions: p,
            ..Default::default()
        },
        memory,
        ..Default::default()
    };
    bindings::defaults(&mut ctx, id, group)?;
    bindings::config(db, &mut ctx, e.config_dir, &e.harness)?;
    bindings::merge(db, &mut ctx, &e.resources, None)?;
    if let Some((grants, primary)) = scope {
        bindings::merge(db, &mut ctx, &grants, primary)?;
    }
    Ok(ctx)
}
fn delta(db: &Connection, id: i64, target: &str) -> Result<Vec<ExternalMessage>> {
    let mut st=db.prepare("SELECT t.id,t.message,s.name,t.reply FROM turns t JOIN staff s ON s.id=t.target
      WHERE t.room=?1 AND t.reply IS NOT NULL AND t.failed=0 AND t.id>coalesce((SELECT max(id) FROM turns WHERE room=?1 AND target=?2 AND reply IS NOT NULL AND failed=0 AND id NOT IN (SELECT turn FROM code_updates)),0) ORDER BY t.id").map_err(|_|ERR)?;
    let mut rows = st.query(params![id, target]).map_err(|_| ERR)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(|_| ERR)? {
        let seq: i64 = row.get(0).map_err(|_| ERR)?;
        out.push(ExternalMessage {
            id: format!("{id}/{seq}/input"),
            author: "用户".into(),
            content: row.get(1).map_err(|_| ERR)?,
        });
        out.push(ExternalMessage {
            id: format!("{id}/{seq}/answer"),
            author: row.get(2).map_err(|_| ERR)?,
            content: row.get(3).map_err(|_| ERR)?,
        });
    }
    Ok(out)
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
        || e.name.is_empty()
        || e.name.contains('@')
        || e.name.chars().any(char::is_whitespace)
        || e.name.chars().count() > 24
        || e.title.trim().is_empty()
        || e.title.chars().count() > 100
        || e.note.chars().count() > 2000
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
pub(super) async fn guide(
    State(app): State<App>,
    Path((kind, id)): Path<(String, String)>,
) -> Result<Json<String>> {
    let db = app.db.lock().map_err(|_| ERR)?;
    match kind.as_str() {
        "employees" => {
            employee(&db, &id)?;
        }
        "groups" => {
            let n: i64 = id.parse().map_err(|_| BAD)?;
            if n.to_string() != id || room(&db, n)?.dm {
                return Err(BAD);
            }
        }
        _ => return Err(BAD),
    }
    guides::read(&kind, &id).map(Json)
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
    let mut st=db.prepare("SELECT r.id,r.dm,r.body,t.id,t.message,t.reply,t.target,t.failed,t.stamp,EXISTS(SELECT 1 FROM turns p WHERE p.room=r.id AND p.reply IS NULL AND p.failed=0) FROM rooms r LEFT JOIN turns t ON t.id=(SELECT max(id) FROM turns WHERE room=r.id) ORDER BY t.id DESC,r.id").map_err(|_|ERR)?;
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
    let mut configs = BTreeMap::new();
    for h in harnesses() {
        configs.insert(h, resources::default_config(db, h)?);
    }
    Ok(
        json!({"defaults":configs,"guides":{"employees":guides::PERSONAL,"groups":guides::GROUP},"harnesses":harnesses(),"staff":staff,"rooms":rooms}),
    )
}
pub(super) async fn messages(
    State(app): State<App>,
    Path(id): Path<i64>,
    axum::extract::Query(q): axum::extract::Query<BTreeMap<String, i64>>,
) -> Result<Json<Vec<Value>>> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let mut st=db.prepare("SELECT id,target,message,reply,failed,stamp,session FROM turns WHERE room=? AND id<? ORDER BY id DESC LIMIT 50").map_err(|_|ERR)?;
    let rows=st.query_map(params![id,q.get("before").copied().unwrap_or(i64::MAX)],|r|Ok(json!({"id":r.get::<_,i64>(0)?,"target":r.get::<_,String>(1)?,"message":r.get::<_,String>(2)?,"reply":r.get::<_,Option<String>>(3)?,"failed":r.get::<_,bool>(4)?,"stamp":r.get::<_,i64>(5)?,"session":r.get::<_,Option<i64>>(6)?}))).map_err(|_|ERR)?;
    let mut v = rows
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(|_| ERR)?;
    v.reverse();
    Ok(Json(v))
}
#[derive(Deserialize, Default)]
pub(super) struct Message {
    #[serde(default)]
    collaborate: bool,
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
    let (turn, target, session, mut prompt) = {
        let db = app.db.lock().map_err(|_| ERR)?;
        let r = room(&db, id)?;
        if pending(&db, id)? {
            return Err(CONFLICT);
        }
        let target = if m.collaborate {
            if r.dm {
                return Err(BAD);
            }
            r.space.lead.clone()
        } else {
            recipient(&db, &r.space, &message)?
        };
        let mut prompt = profile(&db, Some(id), &target)?;
        prompt.memory.extend(automation::recall(&db, id, &message)?);
        if !r.dm {
            prompt.messages = delta(&db, id, &target)?;
        }
        db.execute(
            "INSERT INTO turns(room,target,message) VALUES(?,?,?)",
            params![id, target, message],
        )
        .map_err(|_| ERR)?;
        (
            db.last_insert_rowid(),
            target.clone(),
            format!("room/{}/{target}", r.uid),
            prompt,
        )
    };
    tokio::spawn(async move {
        let prepared = !m.collaborate
            || meeting::coordinate(&app, id, turn, &message, &mut prompt)
                .await
                .is_ok();
        let output = if prepared {
            app.invoke(
                &target,
                session,
                format!("turn/{turn}"),
                if m.collaborate {
                    format!("{message}\n请汇总本轮分工结果和未完成事项。")
                } else {
                    message.clone()
                },
                prompt,
            )
            .await
            .ok()
        } else {
            None
        };
        let result = app.db.lock().map_err(|_| ERR).and_then(|db| {
            db.execute(
                "UPDATE turns SET reply=?,session=?,failed=? WHERE id=?",
                params![
                    output.as_ref().map(|e| &e.output.answer),
                    output.as_ref().map(|e| e.session_id),
                    output.is_none(),
                    turn
                ],
            )
            .map_err(|_| ERR)?;
            if output.is_some() {
                automation::on_turn(&db, id, turn, &message)?;
            }
            Ok(())
        });
        if result.is_err() {
            eprintln!("Unable to persist turn {turn}")
        }
    });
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
    fn group_includes_roles_without_private_notes() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        db.execute(
            "UPDATE staff SET body=json_set(body,'$.note','dm-only') WHERE id='max'",
            [],
        )
        .unwrap();
        let mut space = direct("max");
        space.edit = serde_json::from_value(json!({"guide":"group-only"})).unwrap();
        space.roles.insert("eva".into(), "设计负责人".into());
        let group = insert(&db, &space, false).unwrap();
        let ctx = profile(&db, Some(group), "max").unwrap();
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
        assert!(!context.contains("group-only") && ctx.memory.is_empty());
        assert!(profile(&db, Some(1), "max").unwrap().memory == ["dm-only"]);
        assert!(profile(&db, Some(group), "leo").is_err());
        init(&db).unwrap();
        assert_eq!(room(&db, group).unwrap().space.lead, "max");
    }
    #[test]
    fn group_delta_only_advances_on_success() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        db.execute_batch("INSERT INTO turns(room,target,message,reply,failed) VALUES
         (1,'max','mine','done',0),(1,'eva','other','news',0),(2,'eva','secret','private',0),(1,'max','failed',NULL,1);").unwrap();
        let items = delta(&db, 1, "max").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].content, "other");
        assert_eq!(items[1].author, "Eva");
        assert!(delta(&db, 1, "eva").unwrap().is_empty());
    }
    #[test]
    fn distinct_rooms_and_history() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        let a = room(&db, 1).unwrap();
        let b = room(&db, 2).unwrap();
        assert_ne!(a.uid, b.uid);
        db.execute(
            "INSERT INTO turns(room,target,message,reply) VALUES(1,'max','unique-history','ok')",
            [],
        )
        .unwrap();
        assert!(history(&db, 1).unwrap().contains("unique-history"));
        assert!(!history(&db, 2).unwrap().contains("unique-history"));
    }
}
#[cfg(test)]
mod delivery_tests {
    use super::*;
    #[test]
    fn deltas_are_per_employee_and_skip_failures() {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        db.execute_batch("INSERT INTO turns(room,target,message,reply) VALUES(1,'max','a','A'),(1,'eva','b','B'),(2,'eva','c','C'); INSERT INTO turns(room,target,message,failed) VALUES(1,'max','d',1);").unwrap();
        assert_eq!(delta(&db, 1, "max").unwrap().len(), 2);
        assert_eq!(delta(&db, 1, "eva").unwrap().len(), 0);
        assert_eq!(delta(&db, 1, "leo").unwrap().len(), 4);
    }
}

#[test]
fn employee_execution_choice() {
    let mut e: Employee = serde_json::from_value(json!({"name":"Test","title":"QA"})).unwrap();
    assert_eq!(e.harness, "pi");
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
        let mut a = profile(&db, Some(first), "max").unwrap();
        let mut b = profile(&db, Some(first), "eva").unwrap();
        let c = profile(&db, Some(other), "max").unwrap();
        assert_eq!(mount(&a, "/personal"), mount(&c, "/personal"));
        assert_ne!(mount(&a, "/personal"), mount(&b, "/personal"));
        assert_eq!(mount(&a, "/shared"), mount(&b, "/shared"));
        assert_ne!(mount(&a, "/shared"), mount(&c, "/shared"));
        let dm = profile(&db, Some(1), "max").unwrap();
        assert_eq!(dm.settings.workspace.mounts.len(), 1);
        bindings::session(&mut a, 41).unwrap();
        assert_eq!(a.settings.workspace.cwd, "/work");
        fs::write(format!("{}/out", mount(&a, "/work")), "done").unwrap();
        let mut next = profile(&db, Some(first), "max").unwrap();
        bindings::session(&mut next, 41).unwrap();
        assert_eq!(next.settings.workspace, a.settings.workspace);
        bindings::review(&mut b, 41).unwrap();
        bindings::session(&mut b, 42).unwrap();
        assert_eq!(mount(&b, "/delivery"), mount(&a, "/work"));
        assert!(
            b.settings
                .workspace
                .mounts
                .iter()
                .all(|m| m.readonly == (m.target != "/personal"))
        );
        assert_ne!(mount(&b, "/work"), mount(&a, "/work"));
    }
}
