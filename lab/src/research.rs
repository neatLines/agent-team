use super::*;

pub(super) fn install_runner(
    path: &std::path::Path,
    task: Option<&task::Task>,
) -> std::io::Result<()> {
    fs::write(path.join("runner.mjs"), include_str!("../runner.mjs"))?;
    fs::write(
        path.join("experiment.mjs"),
        include_str!("../web/engine.mjs"),
    )?;
    if let Some(t) = task {
        fs::write(path.join("task.mjs"), &t.spec.engine)?;
        return fs::write(path.join("engine.mjs"), include_str!("../tasks/custom.mjs"));
    }
    fs::write(
        path.join("engine.mjs"),
        include_str!("../tasks/snake/engine.mjs"),
    )
}
pub(super) fn read_version(
    coach: &Coach,
    id: &str,
    task: Option<&task::Task>,
) -> managed_agents_sdk::Result<String> {
    if id == "base" {
        return Ok(task
            .map(|t| t.spec.policy.clone())
            .unwrap_or_else(|| include_str!("../tasks/snake/policy.mjs").to_owned()));
    }
    let key = Uuid::parse_str(id)?;
    Ok(fs::read_to_string(coach.dir.join(format!("{key}.mjs")))?)
}

pub(super) async fn improve(coach: &Coach, input: Input) -> managed_agents_sdk::Result<Value> {
    let id = Uuid::new_v4();
    let root = coach.dir.join(id.to_string());
    let path = root.join("work");
    let base = read_version(coach, &input.parent, input.task.as_ref())?;
    fs::create_dir_all(&path)?;
    fs::write(path.join("policy.mjs"), &base)?;
    let archive = archive::Snapshot::create(&root, &input, |id| {
        read_version(coach, id, input.task.as_ref())
    })?;
    install_runner(&path, input.task.as_ref())?;
    let judge = root.join("judge");
    fs::create_dir(&judge)?;
    let runtime = coach
        .runtimes
        .get(&input.researcher.adapter)
        .ok_or("adapter unavailable")?;
    let mut config = runtime.config.clone();
    config.workspace.cwd = "/work".into();
    config.workspace.mounts.push(archive.mount());
    config.workspace.mounts.push(Mount {
        source: judge.to_string_lossy().into_owned(),
        target: "/judge".into(),
        readonly: true,
    });
    config.workspace.mounts.push(Mount {
        source: path.to_string_lossy().into_owned(),
        target: "/work".into(),
        readonly: false,
    });
    let agent_id = agent_id(input.seat);
    coach
        .client
        .configure(&agent_id, &input.researcher.profile(&runtime.defaults))
        .await?;
    coach.monitors[input.seat].stage("启动中", "创建 SDK 会话");
    let session = coach
        .client
        .session(&SessionInput {
            request_id: id.to_string(),
            agent_id,
        })
        .await?;
    let result = async {
        session.configure(&config).await?;
        rewrite(&session, coach, id, &input, base).await
    }
    .await;

    // A failed judge must not discard a completed researcher's final report.
    let result = match result {
        Err(e)
            if let Ok(reply) = session.result("rewrite")
                && !reply.output.answer.is_empty() =>
        {
            eprintln!("Lab judge: {e}");
            Ok(
                json!({"error":"候选未通过检查或评测","note":reply.output.answer,"researcher":input.researcher}),
            )
        }
        result => result,
    };
    if let Err(e) = session.close().await {
        eprintln!("Lab cleanup: {e}");
    }
    result
}

pub(super) fn policy_source<'a>(
    status: i32,
    output: &'a str,
    base: &str,
) -> managed_agents_sdk::Result<&'a str> {
    let (size, source) = output.split_once('\n').ok_or("missing policy")?;
    if status != 0
        || size.trim().parse::<usize>()? != source.len()
        || source.trim().is_empty()
        || source.trim() == base.trim()
    {
        return Err("missing, incomplete or unchanged policy".into());
    }
    Ok(source)
}

async fn rewrite(
    session: &managed_agents_sdk::sessions::Session,
    coach: &Coach,
    id: Uuid,
    input: &Input,
    base: String,
) -> managed_agents_sdk::Result<Value> {
    let judge = coach.dir.join(id.to_string()).join("judge");

    let monitor = &coach.monitors[input.seat];
    monitor.stage(
        "启动中",
        &format!("等待执行器就绪 · 研究限时 {} 分钟", RESEARCH_SECONDS / 60),
    );
    let seed = input.seed;
    let msg = Message::new("rewrite", input.prompt());
    let reply = match tokio::time::timeout(
        std::time::Duration::from_secs(WATCH_SECONDS),
        monitor.watch(session, &msg),
    )
    .await
    {
        Ok(r) => r?,
        Err(_) => {
            let _ = session.interrupt(&msg.request_id).await;
            monitor.stage("超时", "等待执行器超时，已请求中断");
            return Err("agent timeout".into());
        }
    };
    let mut researcher = input.researcher.clone();
    if !reply.output.model.is_empty() {
        researcher.model = reply.output.model;
    }
    let mut delivery = json!({"researcher":researcher,"note":reply.output.answer});
    let result = session
        .environment()
        .exec_full(
            "if test -f knowledge.json && test ! -L knowledge.json; then cat knowledge.json; fi"
                .into(),
        )
        .await?;
    if result.exit_code != 0 {
        return Err("unable to read knowledge.json".into());
    }
    if !result.stdout.trim().is_empty() {
        if let Some(finding) = knowledge::Finding::parse(&result.stdout) {
            delivery["knowledge"] = json!(finding);
            if finding.only {
                monitor.stage("研究发现", "仅提交研究发现，保留原策略");
                return Ok(delivery);
            }
        } else {
            monitor.stage(
                "检查中",
                "knowledge.json 格式不完整，未收录发现，继续检查代码",
            );
            delivery["warning"] = json!("研究发现格式不完整，未收录");
        }
    }
    let candidate: managed_agents_sdk::Result<[String; 12]> = async {
        monitor.stage("检查中", "读取候选 policy.mjs");
        let command =
            "test -f policy.mjs && test ! -L policy.mjs && wc -c < policy.mjs && cat policy.mjs";
        let output = session.environment().exec_full(command.into()).await?;
        let source = policy_source(output.exit_code, &output.stdout, &base).inspect_err(|_| {
            monitor.stage("检查失败", "候选源码缺失、未修改或传输不完整");
        })?;
        // Rebuild the judge in a separate directory from the captured source.
        fs::write(judge.join("policy.mjs"), source)?;
        install_runner(&judge, input.task.as_ref())?;
        monitor.stage(
            "评测中",
            &format!(
                "policy.mjs {} → {} 字节 · 开始 12 局仿真",
                base.len(),
                source.len()
            ),
        );
        let output = session
            .environment()
            .exec(format!(
                "cd /judge && timeout -k 1 10 node --max-old-space-size=128 runner.mjs {seed} judge"
            ))
            .await?;
        if output.exit_code != 0 {
            monitor.stage("评测失败", "候选执行失败或超时");
            return Err("simulation failed".into());
        }
        let paths: [String; 12] = serde_json::from_str(output.stdout.trim())?;
        if input.task.is_some() && task::validate_scores(&paths).is_err() {
            return Err("invalid custom scores".into());
        }
        fs::write(coach.dir.join(format!("{id}.mjs")), source)?;
        Ok(paths)
    }
    .await;
    match candidate {
        Ok(paths) => {
            delivery["paths"] = json!(paths);
            delivery["id"] = json!(id.to_string());
        }
        Err(e) => {
            eprintln!("Lab candidate: {e}");
            delivery["error"] = json!("候选未通过检查或评测");
        }
    }
    Ok(delivery)
}
