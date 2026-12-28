use super::*;
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Assignment {
    member: String,
    task: String,
    #[serde(default)]
    after: BTreeSet<String>,
}

fn plan(raw: &str, members: &BTreeMap<String, String>) -> Result<Vec<Assignment>> {
    let i = raw.find('[').ok_or(BAD)?;
    let end = raw.rfind(']').ok_or(BAD)?;
    let entries: Vec<Assignment> =
        serde_json::from_str(raw.get(i..=end).ok_or(BAD)?).map_err(|_| BAD)?;
    if entries.is_empty() || entries.len() > 4 {
        return Err(BAD);
    }
    let mut names = BTreeSet::new();
    for a in &entries {
        if !members.contains_key(&a.member)
            || !names.insert(&a.member)
            || a.task.trim().is_empty()
            || a.task.chars().count() > 800
        {
            return Err(BAD);
        }
    }
    // Only schedule a graph once all dependencies are known to be satisfiable.
    let mut done = BTreeSet::new();
    for _ in 0..entries.len() {
        let node = entries
            .iter()
            .find(|a| !done.contains(&a.member) && a.after.is_subset(&done))
            .ok_or(BAD)?;
        done.insert(node.member.clone());
    }
    Ok(entries)
}

struct Work {
    id: i64,
    task: Task,
    role: Conversation,
    key: String,
    step: Assignment,
}

fn prepare(
    db: &Connection,
    id: i64,
    turn: i64,
    goal: &str,
    steps: Vec<Assignment>,
    members: &BTreeMap<String, String>,
) -> Result<Vec<Work>> {
    let tx = db.unchecked_transaction().map_err(|_| ERR)?;
    let mut nodes = Vec::new();
    for step in steps {
        let owner = members.get(&step.member).ok_or(BAD)?.clone();
        let mut role = profile(&tx, Some(id), &owner)?;
        role.memory.extend(automation::recall(&tx, id, goal)?);
        let mut task = Task::new(Draft {
            resources: vec![],
            workspace: None,
            title: step.task.chars().take(80).collect(),
            details: format!("共同目标：{goal}\n你的分工：{}", step.task),
            owner,
            reviewer: String::new(),
            memory: false,
            room: Some(id),
        });
        task.transition("start", 0)?;
        if !step.after.is_empty() {
            task.report = format!(
                "等待交接 · {}",
                step.after.iter().cloned().collect::<Vec<_>>().join("、")
            );
        }
        tx.execute(
            "INSERT INTO tasks(body) VALUES(?)",
            [json!(task).to_string()],
        )
        .map_err(|_| ERR)?;
        let tid = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO delegates(turn,task) VALUES(?,?)",
            params![turn, tid],
        )
        .map_err(|_| ERR)?;
        let key = tx
            .query_row("SELECT uid FROM tasks WHERE id=?", [tid], |r| r.get(0))
            .map_err(|_| ERR)?;
        nodes.push(Work {
            id: tid,
            task,
            role,
            key,
            step,
        });
    }
    for node in &nodes {
        for name in &node.step.after {
            let upstream = nodes.iter().find(|w| &w.step.member == name).ok_or(BAD)?;
            tx.execute(
                "INSERT INTO meeting_edges(task,upstream,original) VALUES(?,?,?)",
                params![node.id, upstream.id, node.task.input.details],
            )
            .map_err(|_| ERR)?;
        }
    }
    tx.commit().map_err(|_| ERR)?;
    Ok(nodes)
}

#[derive(Deserialize)]
struct Question {
    ask: String,
    question: String,
}

async fn discuss(app: &App, node: &mut Work, members: &BTreeMap<String, String>) -> Result<()> {
    let session = format!("meeting/{}/work", node.key);
    let owner = &node.task.input.owner;
    let request = format!(
        "{}\n如需咨询同事，可回复 {{\"ask\":\"姓名\",\"question\":\"问题\"}}，否则直接交付。",
        node.task.input.details
    );
    let first = app
        .invoke(
            owner,
            session.clone(),
            session.clone(),
            request,
            node.role.clone(),
        )
        .await?;
    node.task.work = Some(first.session_id);
    let raw = first.output.answer.trim();
    let raw = raw
        .strip_prefix("```json")
        .unwrap_or(raw)
        .trim_end_matches("```")
        .trim();
    let Ok(q) = serde_json::from_str::<Question>(raw) else {
        node.task.output = first.output.answer;
        return Ok(());
    };
    let dest = members.get(&q.ask).filter(|s| *s != owner).ok_or(BAD)?;
    if q.question.trim().is_empty() || q.question.chars().count() > 1200 {
        return Err(BAD);
    }
    let role = {
        let db = app.db.lock().map_err(|_| ERR)?;
        profile(&db, node.task.input.room, dest)?
    };
    let key = format!("meeting/{}/consult", node.key);
    let reply = app
        .invoke(
            dest,
            key.clone(),
            key,
            format!(
                "请直接回复 {} 提出的问题，仅供讨论，请勿再转交。\n讨论背景：{}\n问题：{}",
                node.step.member, node.task.input.details, q.question
            ),
            role,
        )
        .await?;
    node.task.report = format!(
        "{} → {}：{}\n{} · Session {}：{}",
        node.step.member, q.ask, q.question, q.ask, reply.session_id, reply.output.answer
    );
    app.save(node.id, &node.task)?;
    node.role.memory.push(node.task.report.clone());
    let final_event = app
        .invoke(
            owner,
            session.clone(),
            format!("{session}/answer"),
            "结合刚才同事的答复，直接给出最终交付。".into(),
            node.role.clone(),
        )
        .await?;
    node.task.output = final_event.output.answer;
    Ok(())
}

async fn execute(
    app: App,
    mut node: Work,
    members: Arc<BTreeMap<String, String>>,
) -> Result<(String, Value)> {
    node.task.report.clear();
    let handoff = {
        let db = app.db.lock().map_err(|_| ERR)?;
        automation::refresh_inputs(&db, node.id, &mut node.task)
    };
    if handoff.is_err() {
        node.task.stage = "failed".into();
        node.task.report = "上游未交付，已跳过执行。请先完成依赖任务，再重新启动。".into();
    } else {
        app.save(node.id, &node.task)?;
        if discuss(&app, &mut node, &members).await.is_ok() {
            node.task.stage = "approval".into();
        } else {
            node.task.stage = "failed".into();
            node.task
                .report
                .push_str("\n执行中断，可在任务看板重新执行。");
        }
    }
    app.save(node.id, &node.task)?;
    let report = json!({"member":node.step.member,"task":node.step.task,"after":node.step.after,"answer":node.task.output,"status":node.task.stage,"discussion":node.task.report,"id":node.id});
    Ok((node.step.member, report))
}
pub(super) async fn coordinate(
    app: &App,
    id: i64,
    turn: i64,
    goal: &str,
    context: &mut Conversation,
) -> Result<()> {
    let (room, members, history) = {
        let db = app.db.lock().map_err(|_| ERR)?;
        let r = super::room(&db, id)?;
        let mut members = BTreeMap::new();
        for uid in r.space.roles.keys() {
            let e = employee(&db, uid)?;
            if !e.disabled {
                members.insert(e.name, uid.clone());
            }
        }
        (r, Arc::new(members), super::history(&db, id)?)
    };
    let key = format!("meeting/{}/{turn}/plan", room.uid);
    let prompt = format!(
        "请根据角色拆给 1 至 4 位不同成员，每人最多一次，可选成员为 {:?}。优先委派其他人。独立任务并行执行，after 数组只填写必须先交付的本计划成员姓名，禁止循环依赖。仅返回 JSON 数组，例如 [{{\"member\":\"姓名\",\"task\":\"具体交付要求\",\"after\":[]}}]，不使用代码块。以下历史仅作参考：{history}\n目标：{goal}",
        members.keys()
    );
    let mut leader = context.clone();
    leader.messages.clear();
    let result = app
        .invoke(&room.space.lead, key.clone(), key, prompt, leader)
        .await?;
    let steps = plan(&result.output.answer, &members)?;
    let mut remaining = {
        let db = app.db.lock().map_err(|_| ERR)?;
        prepare(&db, id, turn, goal, steps, &members)?
    };
    let mut pool = tokio::task::JoinSet::new();
    let mut reports = BTreeMap::new();
    while !remaining.is_empty() || !pool.is_empty() {
        while let Some(i) = remaining
            .iter()
            .position(|w| w.step.after.iter().all(|k| reports.contains_key(k)))
        {
            let mut node = remaining.remove(i);
            node.role.memory.push(history.clone());
            pool.spawn(execute(app.clone(), node, members.clone()));
        }
        let (name, report) = pool.join_next().await.ok_or(ERR)?.map_err(|_| ERR)??;
        reports.insert(name, report);
    }
    context
        .memory
        .push(format!("本轮分工与成员报告：{}", json!(reports)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plan_rejects_invalid_members_and_cycles() {
        let members = BTreeMap::from([("Eva".into(), "eva".into()), ("Max".into(), "max".into())]);
        assert!(plan(r#"[{"member":"Leo","task":"x"}]"#, &members).is_err());
        assert!(plan(r#"[{"member":"Max","task":"x","after":["Max"]}]"#, &members).is_err());
        assert!(plan(r#"[{"member":"Max","task":"x","after":["Eva"]},{"member":"Eva","task":"y","after":["Max"]}]"#,&members).is_err());
        assert!(plan(r#"[{"member":"Max","task":"x","after":["Eva"]}]"#, &members).is_err());
        assert!(
            plan(
                r#"[{"member":"Max","task":"x"},{"member":"Max","task":"y"}]"#,
                &members
            )
            .is_err()
        );
        assert!(plan("] malformed [", &members).is_err());
    }

    #[test]
    fn downstream_starts_only_after_success_and_retries_refresh_evidence() {
        let db = Connection::open_in_memory().unwrap();
        super::super::init_fixture(&db).unwrap();
        db.execute_batch("CREATE TABLE tasks (id INTEGER PRIMARY KEY,uid TEXT DEFAULT(hex(randomblob(16))),body TEXT NOT NULL);").unwrap();
        let members = BTreeMap::from([
            ("Eva".into(), "eva".into()),
            ("Max".into(), "max".into()),
            ("Leo".into(), "leo".into()),
        ]);
        let mut group = direct("max");
        group.roles.insert("eva".into(), "设计".into());
        group.roles.insert("leo".into(), "工程".into());
        let room = insert(&db, &group, false).unwrap();
        let steps=plan(r#"[{"member":"Max","task":"汇总","after":["Eva","Leo"]},{"member":"Eva","task":"设计"},{"member":"Leo","task":"实现"}]"#,&members).unwrap();
        let mut nodes = prepare(&db, room, 77, "品牌", steps, &members).unwrap();
        let mut child = nodes.remove(0);
        let activate =
            |child: &mut Work| automation::refresh_inputs(&db, child.id, &mut child.task);
        assert_eq!(activate(&mut child), Err(CONFLICT));
        let save = |node: &mut Work, text: &str| {
            node.task.stage = "approval".into();
            node.task.output = text.to_owned();
            db.execute(
                "UPDATE tasks SET body=? WHERE id=?",
                params![json!(node.task).to_string(), node.id],
            )
            .unwrap();
        };
        save(&mut nodes[0], "草图");
        assert_eq!(activate(&mut child), Err(CONFLICT));
        save(&mut nodes[1], "代码");
        activate(&mut child).unwrap();
        assert!(child.task.input.details.contains("草图"));
        save(&mut nodes[0], "成图");
        activate(&mut child).unwrap();
        assert!(child.task.input.details.contains("成图"));
        assert!(child.task.input.details.contains("代码"));
        assert!(!child.task.input.details.contains("草图"));
    }
}
