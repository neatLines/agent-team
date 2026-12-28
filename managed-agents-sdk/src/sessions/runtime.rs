use super::*;
use crate::{Adx, Cli, Progress};
use serde_json::{Value, json};
use std::time::Instant;
use uuid::Uuid;
type Reply = (ModelOutput, Option<Value>);

fn prompt(
    ctx: &RunContext,
    profile: &Profile,
    message: &str,
    prev: &Value,
) -> (String, Vec<String>) {
    let mut parts = vec![];
    if prev.is_null() {
        let mut info = vec![profile.instructions.clone(), ctx.instructions.clone()];
        let w = &ctx.workspace;
        let ro: Vec<_> = w
            .mounts
            .iter()
            .filter(|m| {
                m.readonly
                    && !m.target.starts_with("/run/secrets/")
                    && !m.target.starts_with("/skills/")
                    && m.target != "/harness-config"
            })
            .map(|m| m.target.as_str())
            .collect();
        let mut dirs = format!("工作目录 {}", w.cwd);
        if !ro.is_empty() {
            dirs.push_str(&format!("，只读 {}", ro.join("、")))
        }
        info.push(dirs);
        info.retain(|s| !s.is_empty());
        parts.push(format!("【会话指令与工作环境】\n{}", info.join("\n")));
    }
    let mut seen: Vec<String> = serde_json::from_value(prev["seen"].clone()).unwrap_or_default();
    let extra: Vec<_> = ctx
        .messages
        .iter()
        .filter(|m| {
            if seen.contains(&m.id) {
                false
            } else {
                seen.push(m.id.clone());
                true
            }
        })
        .collect();
    if !ctx.memory.is_empty() {
        parts.push(format!("参考资料：{}", json!(ctx.memory)))
    }
    if !extra.is_empty() {
        parts.push(format!("新增外部消息：{}", json!(extra)))
    }
    parts.push(message.into());
    seen.drain(..seen.len().saturating_sub(2048));
    (parts.join("\n"), seen)
}
fn invoke(profile: Profile, p: &Value, db: &Db) -> Option<Reply> {
    let id = p["run_id"].as_i64()?;
    let key = p["env_key"].as_str()?;
    let adapter = profile.adapter.as_deref().unwrap_or("pi");
    let tool = |name: &str, detail: &str| {
        if let Ok(c) = db.lock() {
            let _ = c.execute(
                "UPDATE live SET tools=json_insert(tools,'$[#]',json(?)) WHERE run=?",
                params![json!({"name":name,"detail":detail}).to_string(), id],
            );
        }
    };
    let start = Instant::now();
    let limit = profile.timeout_seconds.unwrap_or(600);
    let run = || -> crate::Result<Reply> {
        let ctx: RunContext = serde_json::from_value(p["context"].clone())?;
        let adx = Adx::from_env()?;
        let (mut lease, reused) =
            lease::Lease::acquire(&db.runtime, &adx, key, adapter, ctx.workspace.clone())?;
        let env = &lease.env;
        tool("environment", &env.id);
        tool(if reused { "reuse" } else { "create" }, adapter);
        let persistent = ctx
            .workspace
            .mounts
            .iter()
            .any(|m| m.target == "/personal" && !m.readonly);
        let root = if persistent {
            format!("/personal/.agents/{adapter}")
        } else {
            "/tmp".into()
        };
        let prior = &p["checkpoint"];
        let old = prior["dir"].as_str().and_then(|s| Uuid::parse_str(s).ok());
        let home_for = |dir| format!("{root}/team-cli-{dir}");
        let mut checkpoint = &Value::Null;
        if prior["adapter"] == adapter
            && let Some(dir) = old
            && let Some(commit) = prior["commit"]
                .as_str()
                .and_then(|s| Uuid::parse_str(s).ok())
        {
            let marker = format!("{}/commit", home_for(dir));
            let status = adx.exec(
                env,
                "/tmp",
                &format!("test \"$(cat {marker})\" = {commit} && rm {marker}"),
                &json!({}),
            )?;
            if status["exit_code"] == 0 {
                checkpoint = prior;
            }
        }
        let dir = if checkpoint.is_null() {
            Uuid::new_v4()
        } else {
            old.ok_or("invalid checkpoint")?
        };
        let home = home_for(dir);
        let session = checkpoint["session"].as_str();
        let (text, seen) = prompt(
            &ctx,
            &profile,
            p["message"].as_str().ok_or("missing message")?,
            checkpoint,
        );
        tool(
            adapter,
            if session.is_some() {
                "原生会话续接"
            } else {
                "原生会话建立"
            },
        );
        let cli = Cli {
            model: &profile.model,
            adapter,
            home: &home,
            session,
            cwd: &ctx.workspace.cwd,
            credentials: lease.keys(),
            envs: lease.envs(),
            timeout: limit,
        };
        let reply = adx.send(
            env,
            cli,
            &text,
            || jobs::control(db, id, start, limit),
            |event| match event {
                Progress::Tool(name) => tool(&name, adapter),
                Progress::Paused => jobs::acknowledge(db, id, true),
                Progress::Resumed => jobs::acknowledge(db, id, false),
            },
        )?;
        let answer = lease.redact(reply.answer.trim().into())?;
        let commit = Uuid::new_v4();
        adx.check(env, &format!("printf %s {commit} >{home}/commit"))?;
        lease.home = Some(home);
        lease.save(&db.runtime.bindings, key, false)?;
        tool("idle", &env.id);
        db.lock().map_err(|_| "database busy")?.execute(
            "UPDATE live SET model=?,input=?,output=? WHERE run=?",
            params![
                reply.model,
                i64::try_from(reply.input)?,
                i64::try_from(reply.output)?,
                id
            ],
        )?;
        Ok((
            ModelOutput {
                answer,
                model: reply.model,
            },
            Some(
                json!({"adapter":adapter,"dir":dir.to_string(),"commit":commit.to_string(),"session":reply.session,"seen":seen}),
            ),
        ))
    };
    let result = run();
    jobs::finish(db, id);
    if let Err(error) = &result {
        eprintln!("session execution failed: {error}");
        tool("error", "ADX 会话执行失败");
        if lease::release(&db.runtime.bindings, key).is_err() {
            tool("cleanup", "pending")
        }
    }
    result.ok()
}

pub(crate) fn execute(
    db: Db,
    id: i64,
    input: RunInput,
    call: impl FnOnce(&serde_json::Value, Profile) -> Option<Reply>,
) -> SdkResult<Event> {
    let context = serde_json::to_string(&input.context).map_err(|_| ERR)?;
    let (run_id, checkpoint, key, profile) = {
        let mut conn = db.lock().map_err(|_| ERR)?;
        let tx = conn.transaction().map_err(|_| ERR)?;
        let previous = tx
            .query_row(
                "SELECT r.id, r.message, p.state, p.result
             FROM runs r JOIN message_results p ON p.run=r.id
             WHERE r.sid=? AND r.request=?",
                params![id, input.request_id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()
            .map_err(|_| ERR)?;
        if let Some((rid, text, state, result)) = previous {
            let old: Option<String> = tx
                .query_row("SELECT body FROM run_context WHERE run=?", [rid], |r| {
                    r.get(0)
                })
                .optional()
                .map_err(|_| ERR)?;
            if old.map_or(input.context != Default::default(), |v| v != context)
                || text != input.message
                || state == "pending"
            {
                return Err(Error::Conflict);
            }
            let json = result.ok_or(Error::Harness)?;
            return Ok(event(
                id,
                input.request_id,
                text,
                serde_json::from_str(&json).map_err(|_| ERR)?,
            ));
        }
        if tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM archives WHERE sid=?)",
                [id],
                |r| r.get::<_, bool>(0),
            )
            .map_err(|_| ERR)?
        {
            return Err(Error::Conflict);
        }
        // Admit and execute against the same profile, even if edited mid-run.
        let agent_id: String = tx
            .query_row("SELECT agent FROM sessions WHERE id=?", [id], |r| r.get(0))
            .map_err(|_| ERR)?;
        let profile = profiles::get_profile(&tx, &agent_id)?;
        if profile.disabled {
            return Err(Error::Forbidden);
        }
        let busy: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM runs r JOIN message_results p ON p.run=r.id
              WHERE sid=? AND p.state IN ('pending','cancelling'))",
                [id],
                |r| r.get(0),
            )
            .map_err(|_| ERR)?;
        if busy {
            return Err(Error::Conflict);
        }
        let config = session::settings(&tx, id)?;
        if config.workspace != input.context.workspace
            || config.instructions != input.context.instructions
        {
            return Err(Error::Conflict);
        }
        let execution: i64 = tx
            .query_row(
                "INSERT INTO runs(sid,request,message) VALUES(?,?,?) RETURNING id",
                params![id, input.request_id, input.message],
                |r| r.get(0),
            )
            .map_err(|_| ERR)?;
        tx.execute(
            "INSERT INTO message_results(run,state) VALUES (?,'pending')",
            [execution],
        )
        .map_err(|_| ERR)?;
        tx.execute(
            "INSERT INTO run_context VALUES(?,?)",
            params![execution, context],
        )
        .map_err(|_| ERR)?;
        tx.execute("INSERT INTO live(run) VALUES(?)", [execution])
            .map_err(|_| ERR)?;
        let checkpoint: Option<String> = tx
            .query_row("SELECT body FROM checkpoints WHERE sid=?", [id], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|_| ERR)?;
        let checkpoint = checkpoint
            .map(|v| serde_json::from_str::<serde_json::Value>(&v))
            .transpose()
            .map_err(|_| ERR)?;
        let key = env_key(&tx, id)?;
        tx.commit().map_err(|_| ERR)?;
        (execution, checkpoint, key, profile)
    };
    // Release the SQLite lock before waiting on the external model.
    let payload = serde_json::json!({"session_id":id,"env_key":key,"run_id":run_id,"message":input.message,"context":input.context,"checkpoint":checkpoint});
    let (output, next) = call(&payload, profile).unzip();
    let mut conn = db.lock().map_err(|_| ERR)?;
    let tx = conn.transaction().map_err(|_| ERR)?;
    tx.execute("UPDATE live SET elapsed=cast((julianday('now')-started)*86400000 as integer),text=? WHERE run=?",params![output.as_ref().map(|o|o.answer.as_str()).unwrap_or_default(),run_id]).map_err(|_|ERR)?;
    if tx
        .execute(
            "UPDATE message_results SET state='cancelled' WHERE run=? AND state='cancelling'",
            [run_id],
        )
        .map_err(|_| ERR)?
        == 1
    {
        tx.execute("UPDATE live SET text='' WHERE run=?", [run_id])
            .map_err(|_| ERR)?;
        tx.commit().map_err(|_| ERR)?;
        return Err(Error::Conflict);
    }
    if let Some(state) = next.flatten() {
        tx.execute(
            "INSERT INTO checkpoints VALUES(?,?) ON CONFLICT(sid) DO UPDATE SET body=excluded.body",
            params![id, state.to_string()],
        )
        .map_err(|_| ERR)?;
    }
    let encoded = output
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|_| ERR)?;
    let state = if output.is_some() { "done" } else { "unknown" };
    tx.execute(
        "UPDATE message_results SET state=?,result=? WHERE run=?",
        params![state, encoded, run_id],
    )
    .map_err(|_| ERR)?;
    tx.commit().map_err(|_| ERR)?;
    let answer = output.ok_or(Error::Harness)?;
    Ok(event(id, input.request_id, input.message, answer))
}

pub(super) async fn run(db: Db, id: i64, input: RunInput) -> SdkResult<Event> {
    tokio::task::spawn_blocking(move || {
        execute(db.clone(), id, input, |message, profile| {
            invoke(profile, message, &db)
        })
    })
    .await
    .map_err(|_| ERR)?
}

#[cfg(test)]
mod tests {
    #[test]
    fn briefing_and_group_delta_only_once() {
        let ctx = RunContext {
            instructions: "onboard".into(),
            messages: vec![ExternalMessage {
                id: "1".into(),
                author: "a".into(),
                content: "group".into(),
            }],
            ..Default::default()
        };
        let (first, seen) = prompt(&ctx, &Profile::default(), "hello", &Value::Null);
        assert!(first.contains("onboard") && first.contains("group"));
        let (next, _) = prompt(&ctx, &Profile::default(), "more", &json!({"seen":seen}));
        assert_eq!(next, "more");
    }
    use super::*;
    #[test]
    fn retry_does_not_call_model_twice() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(SCHEMA).unwrap();
        conn.execute("INSERT INTO agents VALUES('writer')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO sessions(id,request,agent) VALUES(1,'s','writer')",
            [],
        )
        .unwrap();
        let db = Arc::new(Database {
            conn: Mutex::new(conn),
            _owner: None,
            runtime: RuntimeConfig::default(),
        });
        let req = |key: &str| RunInput {
            context: Default::default(),
            request_id: key.into(),
            message: "hello".into(),
        };
        let key = env_key(&db.lock().unwrap(), 1).unwrap();
        let original = execute(db.clone(), 1, req("1"), |payload, _| {
            assert_eq!(payload["session_id"], 1);
            assert_eq!(payload["env_key"], key);
            Some((
                ModelOutput {
                    answer: "ok".into(),
                    model: "test".into(),
                },
                Some(serde_json::json!({"turn":1})),
            ))
        })
        .unwrap();
        assert_eq!(
            execute(db.clone(), 1, req("1"), |_, _| panic!()).unwrap(),
            original
        );
        assert_eq!(
            execute(db.clone(), 1, req("2"), |payload, _| {
                assert_eq!(payload["checkpoint"]["turn"], 1);
                assert_eq!(payload["env_key"], key);
                None
            })
            .unwrap_err(),
            Error::Harness
        );
        assert_eq!(
            execute(db, 1, req("2"), |_, _| panic!()).unwrap_err(),
            Error::Harness
        );
    }
}
