use super::*;
use managed_agents_sdk::sessions::CommandOutput;

#[derive(Serialize, Deserialize)]
pub(super) struct Delivery {
    pub command: String,
    pub attempts: Vec<Proof>,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Proof {
    attempt: u32,
    phase: String,
    environment: String,
    session: i64,
    exit: i32,
    stdout: String,
}

async fn checked_event(app: &App, event: Event, command: String) -> Result<(Event, CommandOutput)> {
    let session = app.client.get_session(event.session_id).map_err(|_| ERR)?;
    let output = session
        .exec(command)
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    Ok((event, output))
}
fn proof(
    t: &mut Task,
    review: bool,
    (event, code): (Event, CommandOutput),
) -> Result<CommandOutput> {
    let d = t.coding.as_mut().ok_or(ERR)?;

    if code.command != d.command
        || code.environment_id.is_empty()
        || d.attempts
            .iter()
            .any(|p| p.environment == code.environment_id)
    {
        return Err(CONFLICT);
    }
    if review {
        t.review = Some(event.session_id);
        t.report = event.output.answer;
    } else {
        t.work = Some(event.session_id);
        t.output = event.output.answer;
    }
    d.attempts.push(Proof {
        attempt: t.attempt,
        phase: if review { "复核" } else { "执行" }.into(),
        environment: code.environment_id.clone(),
        session: event.session_id,
        exit: code.exit_code,
        stdout: code.stdout.clone(),
    });
    Ok(code)
}
fn rework(t: &mut Task, reason: String) {
    t.stage = "rework".into();
    t.feedback = reason.clone();
    t.report = reason;
}
fn code_context(app: &App, t: &Task, review: bool) -> Result<Conversation> {
    let ctx = bindings::task(
        app,
        &t.input,
        if review {
            Some(t.work.ok_or(ERR)?)
        } else {
            None
        },
    )?;
    require_mount(&ctx, review)?;
    Ok(ctx)
}
pub(super) async fn execute(
    app: &App,
    id: i64,
    key: &str,
    t: &mut Task,
    prompt: &str,
) -> Result<()> {
    let command = t.coding.as_ref().ok_or(ERR)?.command.clone();
    let ctx = code_context(app, t, false)?;
    let review_cwd = match ctx.settings.workspace.cwd.as_str() {
        "/work" => "/delivery".to_owned(),
        path => path.to_owned(),
    };
    let session_key = format!("{key}/work");
    let event = app
        .invoke(
            &t.input.owner,
            session_key.clone(),
            session_key,
            format!("{prompt}\n验收命令：{command}"),
            ctx,
        )
        .await?;
    let code = proof(t, false, checked_event(app, event, command.clone()).await?)?;
    if code.exit_code != 0 {
        rework(
            t,
            format!(
                "执行测试失败，退出码 {}。请修复后重新提交。\n{}",
                code.exit_code, code.stdout
            ),
        );
        return Ok(());
    }
    t.stage = "review".into();
    app.save(id, t)?;
    let ctx = code_context(app, t, true)?;
    if ctx.settings.workspace.cwd != review_cwd {
        return Err(CONFLICT);
    }

    let session_key = format!("{key}/review");
    let event = app
        .invoke(
            &t.input.reviewer,
            session_key.clone(),
            session_key,
            format!("独立复核当前目录中的交付。验收命令：{command}。\n需求：{prompt}\n验收系统只接受精确匹配。通过时最终回复必须只有四个大写字母 PASS，不加格式、标点或报告。未通过时列出具体问题。"),
            ctx,
        )
        .await?;
    let checked = proof(t, true, checked_event(app, event, command.clone()).await?)?;
    if checked.exit_code != 0 {
        rework(
            t,
            format!(
                "独立复测失败，退出码 {}。\n{}",
                checked.exit_code, checked.stdout
            ),
        );
    } else if team::passed(&t.report) {
        t.stage = "approval".into();
    } else {
        rework(t, t.report.clone());
    }
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct Order {
    pub command: String,
    #[serde(flatten)]
    pub draft: Draft,
}
pub(super) async fn create(State(app): State<App>, Json(order): Json<Order>) -> Result<Json<i64>> {
    let draft = order.draft;
    draft.validate()?;
    if order.command.trim().is_empty()
        || order.command.len() > 2048
        || order.command.contains('\0')
        || draft.reviewer.is_empty()
    {
        return Err(BAD);
    }
    draft.room.ok_or(BAD)?;
    require_mount(&bindings::task(&app, &draft, None)?, false)?;
    let id = {
        let db = app.db.lock().map_err(|_| ERR)?;
        profiles(&db, &draft)?;
        let mut t = Task::new(draft);
        t.coding = Some(Delivery {
            command: order.command,
            attempts: vec![],
        });
        db.execute("INSERT INTO tasks(body) VALUES(?)", [json!(t).to_string()])
            .map_err(|_| ERR)?;
        db.last_insert_rowid()
    };
    let _ = change(
        State(app),
        Path(id),
        Json(Action {
            action: "start".into(),
            attempt: 0,
            feedback: String::new(),
        }),
    )
    .await?;
    Ok(Json(id))
}

pub(super) fn announce(app: &App, id: i64, t: &Task) -> Result<()> {
    if t.coding.is_none() {
        return Ok(());
    };
    let db = app.db.lock().map_err(|_| ERR)?;
    let tx = db.unchecked_transaction().map_err(|_| ERR)?;
    let status = match t.stage.as_str() {
        "approval" => "独立复测通过，等待验收",
        "rework" => "需要返工",
        _ => "执行中断",
    };
    let msg = format!(
        "代码任务 T-{id} · 第 {} 次\n{}\n{}",
        t.attempt, t.input.title, t.input.details
    );
    let reply = format!("{}\n{}\n{}", status, t.output, t.report);
    tx.execute(
        "INSERT INTO turns(room,target,message,reply,session) VALUES(?,?,?,?,?)",
        params![t.input.room, t.input.owner, msg, reply, t.work],
    )
    .map_err(|_| ERR)?;
    let turn = tx.last_insert_rowid();
    tx.execute("INSERT INTO code_updates VALUES(?)", [turn])
        .map_err(|_| ERR)?;
    tx.execute(
        "INSERT OR REPLACE INTO delegates VALUES(?,?)",
        params![turn, id],
    )
    .map_err(|_| ERR)?;
    tx.commit().map_err(|_| ERR)
}

fn require_mount(ctx: &Conversation, review: bool) -> Result<()> {
    // The private working directory is allocated once the SDK returns a session ID.
    if !review && ctx.settings.workspace.cwd == "/work" {
        return Ok(());
    }
    if ctx
        .settings
        .workspace
        .mounts
        .iter()
        .any(|m| m.target == ctx.settings.workspace.cwd && m.readonly == review)
    {
        Ok(())
    } else {
        Err(StatusCode::PRECONDITION_FAILED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use managed_agents_sdk::sessions::ModelOutput;
    fn result(env: &str, command: &str) -> (Event, CommandOutput) {
        (
            Event {
                session_id: 5,
                request_id: "test".into(),
                thread_id: "main".into(),
                message: "test".into(),
                output: ModelOutput {
                    model: "pi".into(),
                    answer: "PASS".into(),
                },
            },
            CommandOutput {
                environment_id: env.into(),
                exit_code: 0,
                stdout: "ok".into(),
                command: command.into(),
            },
        )
    }
    #[test]
    fn coding_requires_writable_primary_and_readonly_review() {
        let mut ctx = Conversation::default();
        assert!(require_mount(&ctx, false).is_err());
        ctx.settings.workspace.cwd = "/workspace/1".into();
        ctx.settings
            .workspace
            .mounts
            .push(managed_agents_sdk::sessions::Mount {
                source: "/srv/test".into(),
                target: "/workspace/1".into(),
                readonly: false,
            });
        assert!(require_mount(&ctx, false).is_ok());
        assert!(require_mount(&ctx, true).is_err());
        ctx.settings.workspace.mounts[0].readonly = true;
        assert!(require_mount(&ctx, false).is_err());
        assert!(require_mount(&ctx, true).is_ok());
    }
    #[test]
    fn review_requires_a_new_environment_and_same_command() {
        let mut t = Task::new(Draft {
            resources: vec![],
            workspace: None,
            title: "x".into(),
            details: String::new(),
            owner: "dev".into(),
            reviewer: "qa".into(),
            room: Some(1),
            memory: false,
        });
        t.coding = Some(Delivery {
            command: "node --test".into(),
            attempts: vec![],
        });
        proof(&mut t, false, result("env-a", "node --test")).unwrap();
        assert!(proof(&mut t, true, result("env-a", "node --test")).is_err());
        assert!(proof(&mut t, true, result("env-b", "true")).is_err());
        assert!(t.review.is_none());
        proof(&mut t, true, result("env-b", "node --test")).unwrap();
        assert_eq!(t.coding.unwrap().attempts.len(), 2);
    }
}
