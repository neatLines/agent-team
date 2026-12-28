mod inbox;
pub(crate) mod mcp;
use super::*;
use inbox::return_results;
use managed_agents_sdk::{Interaction, Listener};

pub(super) fn init(db: &Connection) -> Result<()> {
    db.execute_batch("
 CREATE TEMP TABLE IF NOT EXISTS mcp_keys(turn INTEGER PRIMARY KEY, token TEXT UNIQUE);
 CREATE TABLE IF NOT EXISTS dispatch(turn INTEGER PRIMARY KEY REFERENCES turns(id), sender TEXT, state TEXT NOT NULL, root INTEGER, parent INTEGER);
 CREATE INDEX IF NOT EXISTS dispatch_parent ON dispatch(parent);
 CREATE TABLE IF NOT EXISTS responses(request INTEGER PRIMARY KEY REFERENCES dispatch(turn), delivery INTEGER NOT NULL UNIQUE REFERENCES dispatch(turn), automatic INTEGER NOT NULL);
 CREATE TABLE IF NOT EXISTS reports(turn INTEGER REFERENCES turns(id), body TEXT, stamp INTEGER DEFAULT(unixepoch()));
 CREATE INDEX IF NOT EXISTS reports_idx ON reports(turn);
 DROP TRIGGER IF EXISTS record_done;
 DROP TRIGGER IF EXISTS record_post;
 DROP TABLE IF EXISTS completed;
 DROP TABLE IF EXISTS cursors;
 UPDATE dispatch SET state='unknown' WHERE state IN ('running','sending');
 UPDATE turns SET failed=1 WHERE reply IS NULL AND id NOT IN (SELECT turn FROM dispatch WHERE state='queued');").map_err(|_|ERR)
}

fn enqueue(
    db: &Connection,
    room_id: i64,
    target: &str,
    message: &str,
    origin: Option<(&str, i64)>,
    state: &str,
) -> Result<i64> {
    let tx = db.unchecked_transaction().map_err(|_| ERR)?;
    let turn = insert_turn(&tx, room_id, target, message, origin, state)?;
    tx.commit().map_err(|_| ERR)?;
    Ok(turn)
}

fn insert_turn(
    tx: &Connection,
    room_id: i64,
    target: &str,
    message: &str,
    origin: Option<(&str, i64)>,
    state: &str,
) -> Result<i64> {
    let (sender, root) = origin.unzip();
    tx.execute(
        "INSERT INTO turns(room,target,message,reply) VALUES(?,?,?,?)",
        params![room_id, target, message, (state == "notice").then_some("")],
    )
    .map_err(|_| ERR)?;
    let turn = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO dispatch(turn,sender,state,root) VALUES(?,?,?,?)",
        params![turn, sender, state, root.unwrap_or(turn)],
    )
    .map_err(|_| ERR)?;
    Ok(turn)
}

pub(super) fn submit(app: &App, id: i64, text: &str) -> Result<()> {
    let target = {
        let db = app.db.lock().map_err(|_| ERR)?;
        let r = room(&db, id)?;
        if r.space.archived {
            return Err(BAD);
        }
        let to = recipient(&db, &r.space, text)?;
        if employee(&db, &to)?.disabled {
            return Err(CONFLICT);
        }
        enqueue(&db, id, &to, text, None, "queued")?;
        to
    };
    wake(app, id, &target);
    Ok(())
}

fn next(db: &Connection, id: i64, member: &str) -> Result<Option<i64>> {
    db.query_row("SELECT d.turn FROM dispatch d JOIN turns t ON t.id=d.turn WHERE t.room=? AND t.target=? AND d.state='queued' ORDER BY d.sender IS NOT NULL,d.turn LIMIT 1",params![id,member],|r|r.get(0)).optional().map_err(|_|ERR)
}

fn wake(app: &App, id: i64, member: &str) {
    let app = app.clone();
    let member = member.to_owned();
    tokio::spawn(async move {
        if work(&app, id, &member).await.is_err() {
            eprintln!("chat dispatch failed in room {id}")
        }
    });
}
pub(crate) fn recover(app: &App) -> Result<()> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let mut q=db.prepare("SELECT DISTINCT room,target FROM turns JOIN dispatch ON turn=turns.id WHERE state='queued'").map_err(|_|ERR)?;
    for row in q
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|_| ERR)?
    {
        let (id, member) = row.map_err(|_| ERR)?;
        wake(app, id, &member);
    }
    Ok(())
}

pub(super) const LEAD: &str = "你是群负责人，负责协调和最终交付。";

fn text(db: &Connection, turn: i64) -> Result<String> {
    let (message, sender, request): (String, Option<String>, Option<i64>) = db
        .query_row(
            "SELECT t.message,s.name,r.request FROM turns t JOIN dispatch d ON d.turn=t.id
        LEFT JOIN staff s ON s.id=d.sender LEFT JOIN responses r ON r.delivery=t.id WHERE t.id=?",
            [turn],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| ERR)?;
    match (sender, request) {
        (None, _) => Ok(message),
        (Some(name), Some(id)) => Ok(format!("@{name} 回复了你的请求 #{id}：{message}")),
        (Some(name), None) => Ok(format!(
            "@{name} 的请求 #{turn}：{message}\n最终答复自动回传。提前答复可用 team_reply，request_id={turn}。"
        )),
    }
}
fn busy(db: &Connection, id: i64, member: &str) -> Result<bool> {
    db.query_row("SELECT EXISTS(SELECT 1 FROM turns t JOIN dispatch d ON d.turn=t.id WHERE t.room=? AND t.target=? AND d.state='running')",params![id,member],|r|r.get(0)).map_err(|_|ERR)
}
async fn work(app: &App, id: i64, member: &str) -> Result<()> {
    loop {
        let (turn, body, session, prompt) = {
            let db = app.db.lock().map_err(|_| ERR)?;
            if busy(&db, id, member)? {
                return Ok(());
            }
            let Some(turn) = next(&db, id, member)? else {
                return Ok(());
            };
            let r = room(&db, id)?;
            let body = text(&db, turn)?;
            let prompt = profile(&db, id, member);
            db.execute("UPDATE dispatch SET state='running' WHERE turn=?", [turn])
                .map_err(|_| ERR)?;
            (turn, body, format!("room/{}/{member}", r.uid), prompt)
        };
        let result = async { app.invoke(member, session, turn, body, prompt?).await }.await;
        let state = result.as_ref().err().map_or("done", DeliveryFailure::state);
        let output = result.ok();
        let db = app.db.lock().map_err(|_| ERR)?;
        let tx = db.unchecked_transaction().map_err(|_| ERR)?;
        tx.execute(
            "UPDATE turns SET reply=?,session=coalesce(?,session),failed=? WHERE id=?",
            params![
                output.as_ref().map(|e| &e.output.answer),
                output.as_ref().map(|e| e.session_id),
                output.is_none(),
                turn
            ],
        )
        .map_err(|_| ERR)?;
        tx.execute(
            "UPDATE dispatch SET state=? WHERE turn=?",
            params![state, turn],
        )
        .map_err(|_| ERR)?;
        tx.execute("UPDATE turns SET failed=1 WHERE id IN(SELECT turn FROM dispatch WHERE parent=? AND state='sending')",[turn]).map_err(|_|ERR)?;
        tx.execute(
            "UPDATE dispatch SET state='unknown' WHERE parent=? AND state='sending'",
            [turn],
        )
        .map_err(|_| ERR)?;
        let mut recipients = Vec::new();
        if let Some(result) = &output {
            recipients = return_results(&tx, turn, &result.output.answer)?;
        }
        tx.execute("DELETE FROM mcp_keys WHERE turn=?", [turn])
            .map_err(|_| ERR)?;
        tx.commit().map_err(|_| ERR)?;
        drop(db);
        app.changed.notify_waiters();
        for to in recipients {
            wake(app, id, &to);
        }
    }
}

struct Channel {
    app: App,
    id: i64,
    member: String,
    turn: i64,
    root: i64,
}
impl Channel {
    fn post(&self, db: &Connection, message: &str) -> Result<(i64, Option<String>)> {
        let r = room(db, self.id)?;
        if r.dm
            || r.space.archived
            || !r.space.roles.contains_key(&self.member)
            || message.trim().is_empty()
            || message.chars().count() > 6000
        {
            return Err(BAD);
        }
        let directed = message.trim_start().starts_with('@');
        let to = if directed {
            recipient(db, &r.space, message)?
        } else {
            self.member.clone()
        };
        if directed && (to == self.member || employee(db, &to)?.disabled) {
            return Err(BAD);
        }
        // Scope the wake-up budget to one user request, across all its descendants.
        let count: i64 = db
            .query_row(
                "SELECT count(*) FROM dispatch WHERE root=? AND sender IS NOT NULL AND turn NOT IN (SELECT delivery FROM responses)",
                [self.root],
                |r| r.get(0),
            )
            .map_err(|_| ERR)?;
        if count >= 12 {
            return Err(CONFLICT);
        }
        let id = enqueue(
            db,
            self.id,
            &to,
            message,
            Some((&self.member, self.root)),
            if directed { "queued" } else { "notice" },
        )?;
        Ok((id, directed.then_some(to)))
    }
    fn interact(&self, event: Interaction) -> Result<Option<String>> {
        let db = self.app.db.lock().map_err(|_| ERR)?;
        match event {
            Interaction::Report(body) => {
                db.execute(
                    "INSERT INTO reports(turn,body) VALUES(?,?)",
                    params![self.turn, body],
                )
                .map_err(|_| ERR)?;
            }
            Interaction::Poll { can_steer: true } => {
                // Only the user can interrupt an active employee.
                let user:Option<i64>=db.query_row("SELECT turn FROM dispatch JOIN turns ON id=turn
                    WHERE room=? AND target=? AND sender IS NULL AND state='queued' ORDER BY turn LIMIT 1",
                    params![self.id,self.member],|r|r.get(0)).optional().map_err(|_|ERR)?;
                if let Some(turn) = user {
                    let body = text(&db, turn)?;
                    let changed=db.execute("UPDATE dispatch SET state='sending',parent=? WHERE turn=? AND state='queued'",params![self.turn,turn]).map_err(|_|ERR)?;
                    if changed == 1 {
                        return Ok(Some(body));
                    }
                }
            }
            Interaction::Poll { .. } => {}
            Interaction::Accepted => {
                let tx = db.unchecked_transaction().map_err(|_| ERR)?;
                tx.execute("UPDATE turns SET reply='' WHERE id IN (SELECT turn FROM dispatch WHERE parent=? AND state='sending')",[self.turn]).map_err(|_|ERR)?;
                tx.execute(
                    "UPDATE dispatch SET state='injected' WHERE parent=? AND state='sending'",
                    [self.turn],
                )
                .map_err(|_| ERR)?;
                tx.commit().map_err(|_| ERR)?;
            }
            Interaction::Deferred => {
                db.execute("UPDATE dispatch SET state='queued',parent=NULL WHERE parent=? AND state='sending'",[self.turn]).map_err(|_|ERR)?;
            }
        }
        Ok(None)
    }
}

pub(crate) fn attach(
    app: &App,
    turn: i64,
    member: &str,
    sid: i64,
    ctx: &mut Conversation,
) -> Result<Listener> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let (id, root) = db
        .query_row(
            "SELECT room,root FROM turns JOIN dispatch ON id=turn WHERE id=? AND target=?",
            params![turn, member],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .map_err(|_| ERR)?;
    db.execute("UPDATE turns SET session=? WHERE id=?", params![sid, turn])
        .map_err(|_| ERR)?;
    let r = room(&db, id)?;
    let channel = Channel {
        app: app.clone(),
        id,
        member: member.to_owned(),
        turn,
        root,
    };
    if !r.dm {
        let token:String=db.query_row("INSERT INTO mcp_keys(turn,token) VALUES(?,lower(hex(randomblob(32)))) RETURNING token",[turn],|r|r.get(0)).map_err(|_|ERR)?;
        ctx.settings
            .mcp_servers
            .push(managed_agents_sdk::McpServer {
                name: "team".into(),
                url: format!("http://{}/mcp", app.mcp_addr),
                headers: [("X-Team-Key".to_owned(), token)].into(),
            });
        ctx.settings
            .instructions
            .push_str("\n群协作使用 Team MCP 工具，负责人在 /shared/TASKS.md 维护任务清单。");
    }
    ctx.settings
        .instructions
        .push_str("\n长任务在关键步骤用简短可见文本汇报进度，优先处理用户纠正。");
    Ok(Box::new(move |event| match channel.interact(event) {
        Ok(v) => v,
        Err(_) => {
            eprintln!("chat interaction failed for {turn}");
            None
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_personal_guidance_grants_native_delegation() {
        assert!(guides::PERSONAL.contains("可自主使用原生 Subagent"));
        for guide in [LEAD, guides::GROUP] {
            assert!(!guide.contains("Subagent"));
            assert!(!guide.contains("先按职责") && !guide.contains("非关键分支"));
        }
        assert!(LEAD.contains("协调") && LEAD.contains("最终交付"));
        assert!(!LEAD.contains("team send"));
    }

    fn setup() -> Channel {
        let db = Connection::open_in_memory().unwrap();
        init_fixture(&db).unwrap();
        let mut space = direct("max");
        space.roles.insert("eva".into(), "developer".into());
        let id = insert(&db, &space, false).unwrap();
        let turn = enqueue(&db, id, "max", "initial", None, "running").unwrap();
        Channel {
            app: App {
                changed: Default::default(),
                mcp_addr: "127.0.0.1:8788".parse().unwrap(),
                db: Arc::new(Mutex::new(db)),
                client: Arc::new(Client::in_memory().unwrap()),
            },
            id,
            member: "max".into(),
            turn,
            root: turn,
        }
    }
    #[test]
    fn notices_and_progress_are_visible_only_on_the_timeline() {
        let c = setup();
        c.interact(Interaction::Report("compiling".into())).unwrap();
        let db = c.app.db.lock().unwrap();
        assert_eq!(c.post(&db, "ready").unwrap().1, None);
        assert_eq!(next(&db, c.id, "eva").unwrap(), None);
        let count:i64=db.query_row("SELECT count(*) FROM chat_events e JOIN turns t ON e.turn=t.id WHERE e.room=? AND t.message='ready'",[c.id],|r|r.get(0)).unwrap();
        assert_eq!(count, 1);
        assert_eq!(
            db.query_row("SELECT body FROM reports WHERE turn=?", [c.turn], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
            "compiling"
        );
        assert!(
            !profile(&db, c.id, "eva")
                .unwrap()
                .settings
                .instructions
                .contains(LEAD)
        );
    }
    #[test]
    fn users_first_and_receipt_is_not_replayed() {
        let c = setup();
        let user = {
            let db = c.app.db.lock().unwrap();
            assert!(busy(&db, c.id, "max").unwrap());
            assert!(!busy(&db, c.id, "eva").unwrap());
            enqueue(
                &db,
                c.id,
                "max",
                "coworker",
                Some(("eva", c.root)),
                "queued",
            )
            .unwrap();
            enqueue(&db, c.id, "max", "urgent", None, "queued").unwrap()
        };
        let poll = || {
            c.interact(Interaction::Poll { can_steer: true })
                .unwrap()
                .unwrap()
        };
        assert_eq!(poll(), "urgent");
        c.interact(Interaction::Deferred).unwrap();
        assert_eq!(poll(), "urgent");
        c.interact(Interaction::Accepted).unwrap();
        let db = c.app.db.lock().unwrap();
        assert_ne!(next(&db, c.id, "max").unwrap(), Some(user));
        assert_eq!(
            db.query_row("SELECT state FROM dispatch WHERE turn=?", [user], |r| {
                r.get::<_, String>(0)
            })
            .unwrap(),
            "injected"
        );
    }
    #[test]
    fn repeated_requests_share_one_budget() {
        let c = setup();
        let db = c.app.db.lock().unwrap();
        assert!(c.post(&db, "@Max self").is_err());
        assert!(c.post(&db, "@Leo outside").is_err());
        assert_eq!(c.post(&db, "@Eva help").unwrap().1.as_deref(), Some("eva"));
        for _ in 1..12 {
            c.post(&db, "@Eva repeat").unwrap();
        }
        assert!(c.post(&db, "@Eva over budget").is_err());
        assert!(next(&db, c.id, "eva").unwrap().is_some());
    }
    #[test]
    fn completion_order_survives_overlapping_turns_and_restart() {
        let c = setup();
        let db = c.app.db.lock().unwrap();
        let t = enqueue(&db, c.id, "eva", "later", None, "running").unwrap();
        db.execute("UPDATE turns SET reply='first' WHERE id=?", [t])
            .unwrap();
        db.execute("UPDATE turns SET reply='last' WHERE id=?", [c.turn])
            .unwrap();
        let pending = enqueue(&db, c.id, "eva", "next", None, "queued").unwrap();
        init(&db).unwrap();
        let mut st=db.prepare("SELECT t.reply FROM chat_events e JOIN turns t ON e.turn=t.id WHERE e.room=? AND e.answer ORDER BY e.seq").unwrap();
        let answers = st
            .query_map([c.id], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(answers, ["first", "last"]);
        assert_eq!(next(&db, c.id, "eva").unwrap(), Some(pending));
    }
    #[test]
    fn lead_delegates_and_member_returns_in_same_group() {
        let mut c = setup();
        let db = c.app.db.lock().unwrap();
        let group = room(&db, c.id).unwrap();
        assert_eq!(recipient(&db, &group.space, "check").unwrap(), "max");
        assert_eq!(recipient(&db, &group.space, "@Eva check").unwrap(), "eva");
        c.post(&db, "@Eva check").unwrap();
        let request = next(&db, c.id, "eva").unwrap().unwrap();
        assert!(text(&db, request).unwrap().contains("@Max"));
        c.member = "eva".into();
        assert_eq!(
            c.post(&db, "@Max verified").unwrap().1.as_deref(),
            Some("max")
        );
        let result = next(&db, c.id, "max").unwrap().unwrap();
        assert!(text(&db, result).unwrap().contains("verified"));
        assert!(!text(&db, result).unwrap().contains("发回"));
        assert!(c.post(&db, "@Max repeated").is_ok());
    }
    #[test]
    fn inbox_claims_only_peer_messages_and_replies_once() {
        let mut c = setup();
        let db = c.app.db.lock().unwrap();
        let (request, _) = c.post(&db, "@Eva mapping?").unwrap();
        assert_eq!(c.receive(&db, Some(request)).unwrap(), "pending");
        assert!(c.reply(&db, request, "spoof").is_err());
        c.member = "eva".into();
        c.turn = enqueue(&db, c.id, "eva", "busy", None, "running").unwrap();
        let user = enqueue(&db, c.id, "eva", "priority", None, "queued").unwrap();
        assert!(c.receive(&db, Some(request)).is_err());
        assert!(c.receive(&db, None).unwrap().contains("mapping?"));
        assert_eq!(next(&db, c.id, "eva").unwrap(), Some(user));
        assert!(!c.receive(&db, None).unwrap().contains("mapping?"));
        let (answer, _) = c.reply(&db, request, "explicit").unwrap();
        assert!(c.reply(&db, request, "twice").is_err());
        assert!(return_results(&db, c.turn, "unrelated").unwrap().is_empty());
        assert!(return_results(&db, answer, "no loop").unwrap().is_empty());
        c.member = "max".into();
        c.turn = c.root;
        assert!(c.receive(&db, Some(request)).unwrap().contains("explicit"));
        assert!(next(&db, c.id, "max").unwrap().is_none());
    }
    #[test]
    fn automatic_result_survives_restart_without_echo() {
        let c = setup();
        let db = c.app.db.lock().unwrap();
        let (req, _) = c.post(&db, "@Eva help").unwrap();
        db.execute("UPDATE turns SET reply='mapped' WHERE id=?", [req])
            .unwrap();
        db.execute("UPDATE dispatch SET state='done' WHERE turn=?", [req])
            .unwrap();
        assert_eq!(return_results(&db, req, "mapped").unwrap(), vec!["max"]);
        assert!(return_results(&db, req, "mapped").unwrap().is_empty());
        drop(db);
        assert!(
            c.interact(Interaction::Poll { can_steer: true })
                .unwrap()
                .is_none()
        );
        let db = c.app.db.lock().unwrap();
        init(&db).unwrap();
        let result = next(&db, c.id, "max").unwrap().unwrap();
        assert!(text(&db, result).unwrap().contains("mapped"));
        assert!(return_results(&db, result, "thanks").unwrap().is_empty());
    }
    #[test]
    fn merged_request_delivers_once_even_when_parent_was_a_user_message() {
        let mut c = setup();
        let request = {
            let db = c.app.db.lock().unwrap();
            enqueue(
                &db,
                c.id,
                "max",
                "@Max contract",
                Some(("eva", c.root)),
                "queued",
            )
            .unwrap()
        };
        assert!(
            c.interact(Interaction::Poll { can_steer: true })
                .unwrap()
                .is_none()
        );
        let db = c.app.db.lock().unwrap();
        assert_eq!(next(&db, c.id, "max").unwrap(), Some(request));
        let input = c.receive(&db, None).unwrap();
        assert!(input.contains(&format!("#{request}")));
        db.execute("UPDATE turns SET reply='merged' WHERE id=?", [c.turn])
            .unwrap();
        assert_eq!(return_results(&db, c.turn, "merged").unwrap(), vec!["eva"]);
        c.member = "eva".into();

        c.id += 1;
        assert!(c.receive(&db, Some(request)).is_err());
        c.id -= 1;
        assert!(c.receive(&db, Some(request)).unwrap().contains("merged"));
        assert!(c.receive(&db, None).unwrap().contains("暂无"));
    }
    #[tokio::test]
    async fn mcp_tools_are_bound_to_the_running_group_turn() {
        let c = setup();
        let mut ctx = Conversation::default();
        let _listener = attach(&c.app, c.turn, &c.member, 123, &mut ctx).unwrap();
        assert!(ctx.settings.workspace.mounts.is_empty());
        let server = &ctx.settings.mcp_servers[0];
        assert_eq!(server.url, "http://127.0.0.1:8788/mcp");
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("x-team-key", server.headers["X-Team-Key"].parse().unwrap());
        let call = |headers, method: &str, params: Value| {
            mcp::handle(
                State(c.app.clone()),
                headers,
                Json(json!({"jsonrpc":"2.0","method":method,"id":1,"params":params})),
            )
        };
        let value = async |resp: Response| {
            let body = axum::body::to_bytes(resp.into_body(), 65536).await.unwrap();
            serde_json::from_slice::<Value>(&body).unwrap()
        };
        assert_eq!(
            call(Default::default(), "tools/list", json!({}))
                .await
                .unwrap_err(),
            StatusCode::FORBIDDEN
        );
        let listed = value(
            call(headers.clone(), "tools/list", json!({}))
                .await
                .unwrap(),
        )
        .await;
        assert_eq!(listed["result"]["tools"].as_array().unwrap().len(), 5);
        for name in ["team_members", "team_inbox"] {
            let reply = value(
                call(headers.clone(), "tools/call", json!({"name":name}))
                    .await
                    .unwrap(),
            )
            .await;
            assert_eq!(reply["result"]["isError"], false);
        }
        let send = value(
            call(
                headers.clone(),
                "tools/call",
                json!({"name":"team_send","arguments":{"message":"notice"}}),
            )
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(send["result"]["isError"], false);
        let bad = value(
            call(
                headers.clone(),
                "tools/call",
                json!({"name":"team_send","arguments":{"member":"eva","message":"no"}}),
            )
            .await
            .unwrap(),
        )
        .await;
        assert_eq!(bad["error"]["code"], -32602);
        let request = {
            let db = c.app.db.lock().unwrap();
            c.post(&db, "@Eva test").unwrap().0
        };
        let wait = call(
            headers.clone(),
            "tools/call",
            json!({"name":"team_wait","arguments":{"request_id":request,"seconds":3}}),
        );
        let respond = async {
            tokio::task::yield_now().await;
            let db = c.app.db.lock().unwrap();
            return_results(&db, request, "ready").unwrap();
            c.app.changed.notify_waiters();
        };
        let (res, ()) = tokio::join!(wait, respond);
        let output = value(res.unwrap()).await;
        assert!(
            output["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("ready")
        );
        {
            let db = c.app.db.lock().unwrap();
            assert_eq!(next(&db, c.id, &c.member).unwrap(), None);
            db.execute("UPDATE dispatch SET state='done' WHERE turn=?", [c.turn])
                .unwrap();
        }
        assert_eq!(
            call(headers, "tools/list", json!({})).await.unwrap_err(),
            StatusCode::FORBIDDEN
        );
    }
    #[test]
    fn timeline_is_not_the_prompt_even_for_the_lead() {
        let c = setup();
        let db = c.app.db.lock().unwrap();
        let request = c.post(&db, "@Eva REVIEW_SENTINEL").unwrap().0;
        db.execute(
            "UPDATE turns SET reply='ANSWER_SENTINEL' WHERE id=?",
            [request],
        )
        .unwrap();
        c.post(&db, "NOTICE_SENTINEL").unwrap();
        for member in ["max", "eva"] {
            let ctx = profile(&db, c.id, member).unwrap();
            assert!(!json!(ctx).to_string().contains("SENTINEL"));
            assert_eq!(ctx.settings.instructions.contains(LEAD), member == "max");
        }
        assert_eq!(text(&db, c.turn).unwrap(), "initial");
        assert!(text(&db, request).unwrap().contains("REVIEW_SENTINEL"));
    }

    #[test]
    fn no_member_history_tracking_on_startup() {
        let c = setup();
        let db = c.app.db.lock().unwrap();
        db.execute_batch("CREATE TABLE IF NOT EXISTS completed(seq INTEGER); CREATE TABLE IF NOT EXISTS cursors(seen INTEGER);
          CREATE TRIGGER IF NOT EXISTS record_post AFTER INSERT ON turns BEGIN INSERT INTO completed VALUES(new.id); END;").unwrap();
        init(&db).unwrap();
        let count:i64=db.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('completed','cursors','record_post','record_done')",[],|r|r.get(0)).unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn peers_exchange_results_without_waking_the_group_lead() {
        let mut c = setup();
        let db = c.app.db.lock().unwrap();
        let mut space = direct("max");
        space.roles.insert("eva".into(), "review".into());
        space.roles.insert("leo".into(), "test".into());
        c.id = insert(&db, &space, false).unwrap();
        c.member = "eva".into();
        c.turn = enqueue(&db, c.id, "eva", "start", None, "running").unwrap();
        c.root = c.turn;
        let (request, _) = c.post(&db, "@Leo verify").unwrap();
        assert_eq!(next(&db, c.id, "leo").unwrap(), Some(request));
        assert_eq!(next(&db, c.id, "max").unwrap(), None);
        c.member = "leo".into();
        c.turn = enqueue(&db, c.id, "leo", "busy", None, "running").unwrap();
        assert!(c.receive(&db, None).unwrap().contains("verify"));
        let (answer, recipient) = c.reply(&db, request, "peer result").unwrap();
        assert_eq!(recipient, "eva");
        assert_eq!(next(&db, c.id, "eva").unwrap(), Some(answer));
        assert_eq!(next(&db, c.id, "max").unwrap(), None);
        let lead = profile(&db, c.id, "max").unwrap();
        assert_eq!(lead.settings.instructions.matches(LEAD).count(), 1);
        assert!(
            !profile(&db, c.id, "leo")
                .unwrap()
                .settings
                .instructions
                .contains(LEAD)
        );
    }
}
