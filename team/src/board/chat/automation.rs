use super::*;

pub(crate) fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch("
 CREATE TABLE IF NOT EXISTS auto_rules(id INTEGER PRIMARY KEY AUTOINCREMENT,room INTEGER REFERENCES rooms(id),seconds INTEGER,due INTEGER,message TEXT);
 CREATE TABLE IF NOT EXISTS auto_jobs(id INTEGER PRIMARY KEY,room INTEGER REFERENCES rooms(id),source TEXT,body TEXT,rule INTEGER NOT NULL,state TEXT DEFAULT 'queued',due INTEGER DEFAULT(unixepoch()),stamp INTEGER DEFAULT(unixepoch()));
 CREATE INDEX IF NOT EXISTS auto_queue ON auto_jobs(state,due);
 CREATE INDEX IF NOT EXISTS auto_history ON auto_jobs(room,id);
 UPDATE auto_jobs SET state='interrupted' WHERE state='running';")
}

pub(crate) fn on_archive(db: &Connection, id: i64) -> Result<()> {
    db.execute("UPDATE auto_jobs SET state='cancelled', body='' WHERE room=? AND state='queued' AND rule IS NOT NULL",[id]).map_err(|_|ERR)?;
    Ok(())
}

struct Job {
    id: i64,
    room: i64,
    body: String,
}
fn claim(db: &Connection) -> Result<Option<Job>> {
    let tx = db.unchecked_transaction().map_err(|_| ERR)?;
    tx.execute("INSERT INTO auto_jobs(room,source,body,rule) SELECT room,'定时汇报',message,auto_rules.id FROM auto_rules JOIN rooms ON rooms.id=room WHERE seconds>0 AND due<=unixepoch() AND NOT json_extract(rooms.body,'$.archived') AND NOT EXISTS (SELECT 1 FROM auto_jobs WHERE rule=auto_rules.id AND state IN ('queued','running'))",[]).map_err(|_|ERR)?;
    tx.execute(
        "UPDATE auto_rules SET due=unixepoch()+seconds WHERE seconds>0 AND due<=unixepoch()",
        [],
    )
    .map_err(|_| ERR)?;
    let job=tx.query_row("SELECT id,room,body FROM auto_jobs WHERE rule IS NOT NULL AND state='queued' AND due<=unixepoch() ORDER BY due,id LIMIT 1",[],|r|Ok(Job{id:r.get(0)?,room:r.get(1)?,body:r.get(2)?})).optional().map_err(|_|ERR)?;
    if let Some(j) = &job {
        tx.execute("UPDATE auto_jobs SET state='running' WHERE id=?", [j.id])
            .map_err(|_| ERR)?;
    }
    tx.commit().map_err(|_| ERR)?;
    Ok(job)
}

async fn process(app: &App, j: &Job) -> Result<()> {
    {
        let db = app.db.lock().map_err(|_| ERR)?;
        if pending(&db, j.room)? {
            return Err(CONFLICT);
        }
        if room(&db, j.room)?.space.archived {
            return Err(BAD);
        }
    }
    let message = Message {
        message: j.body.clone(),
        ..Default::default()
    };
    send(State(app.clone()), Path(j.room), Json(message)).await?;
    Ok(())
}
async fn tick(app: &App) -> Result<()> {
    let job = {
        let db = app.db.lock().map_err(|_| ERR)?;
        claim(&db)?
    };
    let Some(j) = job else { return Ok(()) };
    let state = match process(app, &j).await {
        Ok(()) => "sent",
        Err(CONFLICT) => "queued",
        Err(_) => "failed",
    };
    app.db.lock().map_err(|_|ERR)?.execute("UPDATE auto_jobs SET state=?1,due=unixepoch()+10,body=CASE WHEN ?1='queued' THEN body ELSE '' END WHERE id=?2",params![state,j.id]).map_err(|_|ERR)?;
    Ok(())
}

pub(crate) fn start(app: App) {
    tokio::spawn(async move {
        loop {
            if tick(&app).await.is_err() {
                eprintln!("Team automation queue unavailable")
            }
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    });
}

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/automation/{room}", get(list).post(change))
        .route(
            "/automation.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../../../web/automation.js"),
                )
            }),
        )
        .route(
            "/automation.css",
            get(|| async {
                (
                    [("content-type", "text/css; charset=utf-8")],
                    include_str!("../../../web/automation.css"),
                )
            }),
        )
}

async fn list(State(app): State<App>, Path(id): Path<i64>) -> Result<Json<Value>> {
    let db = app.db.lock().map_err(|_| ERR)?;
    room(&db, id)?;
    let items = |sql: &str| -> Result<Vec<Value>> {
        let mut st = db.prepare(sql).map_err(|_| ERR)?;
        let rows = st
            .query_map([id], |r| r.get::<_, String>(0))
            .map_err(|_| ERR)?;
        rows.map(|r| serde_json::from_str(&r.map_err(|_| ERR)?).map_err(|_| ERR))
            .collect()
    };
    let rules = items(
        "SELECT json_object('id',id,'seconds',seconds,'due',due,'message',message) FROM auto_rules WHERE room=? AND seconds>0 ORDER BY id DESC",
    )?;
    let jobs = items(
        "SELECT json_object('id',id,'source',source,'state',state,'stamp',stamp,'rule',rule) FROM auto_jobs WHERE room=? AND rule IS NOT NULL ORDER BY id DESC LIMIT 30",
    )?;
    Ok(Json(json!({"rules":rules,"jobs":jobs})))
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Action {
    Rule { seconds: i64, message: String },
    Remove { id: i64 },
}

async fn change(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(action): Json<Action>,
) -> Result<StatusCode> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let tx = db.unchecked_transaction().map_err(|_| ERR)?;
    let r = room(&tx, id)?;
    let changed = match action {
        Action::Rule { seconds, message }
            if !r.space.archived
                && ((60..=31536000).contains(&seconds))
                && !message.trim().is_empty()
                && message.chars().count() <= 2000 =>
        {
            recipient(&tx, &r.space, message.trim())?;
            tx.execute(
                "INSERT INTO auto_rules(room,seconds,due,message) VALUES(?1,?2,unixepoch()+?2,?3)",
                params![id, seconds, message.trim()],
            )
            .map_err(|_| ERR)?
        }
        Action::Remove { id: rule } => {
            tx.execute("UPDATE auto_jobs SET state='cancelled', body='' WHERE room=? AND rule=? AND state='queued'",params![id,rule]).map_err(|_|ERR)?;
            tx.execute(
                "DELETE FROM auto_rules WHERE room=? AND id=?",
                params![id, rule],
            )
            .map_err(|_| ERR)?
        }
        _ => return Err(BAD),
    };
    if changed == 0 {
        return Err(StatusCode::NOT_FOUND);
    }
    tx.commit().map_err(|_| ERR)?;
    Ok(StatusCode::NO_CONTENT)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn database() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        super::super::init_fixture(&db).unwrap();
        init(&db).unwrap();
        db
    }
    #[test]
    fn schedules_coalesce_and_recover() {
        let db = database();
        db.execute(
            "INSERT INTO auto_rules(room,seconds,due,message) VALUES(1,60,1,'进展')",
            [],
        )
        .unwrap();
        let job = claim(&db).unwrap().unwrap();
        assert_eq!(job.body, "进展");
        assert!(claim(&db).unwrap().is_none());
        init(&db).unwrap();
        assert!(claim(&db).unwrap().is_none());
    }

    #[test]
    fn archive_stays_local() {
        let db = database();
        db.execute(
            "INSERT INTO turns(room,target,message,reply) VALUES(1,'max','归档前','好的')",
            [],
        )
        .unwrap();
        on_archive(&db, 1).unwrap();
        assert!(serde_json::from_value::<Action>(json!({"action":"extract"})).is_err());
        assert!(claim(&db).unwrap().is_none());
    }

    #[tokio::test]
    async fn change_only_updates_selected_room() {
        let db = database();
        let app = App {
            changed: Default::default(),
            mcp_addr: "127.0.0.1:8788".parse().unwrap(),
            db: Arc::new(Mutex::new(db)),
            client: Arc::new(Client::in_memory().unwrap()),
        };
        let submit = |room, action| change(State(app.clone()), Path(room), Json(action));
        assert_eq!(
            submit(
                1,
                Action::Rule {
                    seconds: 60,
                    message: "总结".into()
                }
            )
            .await,
            Ok(StatusCode::NO_CONTENT)
        );
        assert_eq!(
            submit(2, Action::Remove { id: 1 }).await,
            Err(StatusCode::NOT_FOUND)
        );
        let Json(snapshot) = list(State(app.clone()), Path(1)).await.unwrap();
        assert!(snapshot.get("notes").is_none());
        assert_eq!(snapshot["rules"][0]["message"], "总结");
        assert_eq!(
            submit(1, Action::Remove { id: 1 }).await,
            Ok(StatusCode::NO_CONTENT)
        );
        let Json(snapshot) = list(State(app), Path(1)).await.unwrap();
        assert_eq!(snapshot, json!({"rules":[],"jobs":[]}));
    }
}
