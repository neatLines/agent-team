use crate::{
    App, Shared,
    catalog::*,
    grade::{Judge, Verdict},
};
use managed_agents_sdk::sessions::{
    Agent, Client, Error, EventKind, Message, Mount, Profile, Session, SessionConfig, SessionInput,
    WorkspaceSpec, config_mount,
};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

pub struct Task<'a> {
    pub spec: &'a AgentSpec,
    pub prompts: &'a [String],
    pub judge: Option<&'a Judge>,
    pub slot: Option<(usize, usize)>,
}

fn fault(err: Error) -> Verdict {
    match err {
        Error::Unknown => Verdict::Unknown,
        Error::TimedOut => Verdict::TimedOut,
        Error::Cancelled => Verdict::Cancelled,
        _ => Verdict::Error(err.to_string()),
    }
}

async fn tools(session: &Session) -> Result<usize, Error> {
    let mut count = 0;
    let mut after = None;
    loop {
        let page = session.events_after(after).await?;
        for ev in &page {
            if ev.kind == EventKind::Tool && ev.data["update"] != true {
                count += 1
            }
            after = Some(ev.id);
        }
        if page.len() < 100 {
            return Ok(count);
        }
    }
}

async fn register(
    client: &Client,
    agent: &AgentSpec,
    index: usize,
    editor: bool,
) -> Result<String, Error> {
    let id = if editor {
        format!("editor-{index}")
    } else {
        format!("candidate-{index}")
    };
    client.register(&Agent { id: id.clone() }).await?;
    client
        .configure(
            &id,
            &Profile {
                adapter: Some(agent.adapter.clone()),
                model: agent.model.clone(),
                reasoning_effort: agent.reasoning_effort.clone(),
                instructions: if editor {
                    String::new()
                } else {
                    agent.instructions.clone()
                },
                ..Default::default()
            },
        )
        .await?;
    Ok(id)
}

fn workspace(path: &Path, task: &Task<'_>, config: &str) -> Result<SessionConfig, Verdict> {
    fs::create_dir(path).map_err(|_| Verdict::Error("无法创建独立工作区".into()))?;
    if let Some(Judge::Javascript { starter, .. }) = task.judge {
        fs::write(path.join("solution.mjs"), starter)
            .map_err(|_| Verdict::Error("无法准备初始代码".into()))?;
    }
    Ok(SessionConfig {
        workspace: WorkspaceSpec {
            cwd: "/work".into(),
            mounts: vec![
                config_mount(&task.spec.adapter, config)
                    .ok_or_else(|| Verdict::Error("不支持的执行器".into()))?,
                Mount {
                    source: path.to_string_lossy().into_owned(),
                    target: "/work".into(),
                    readonly: false,
                },
            ],
        },
        ..Default::default()
    })
}

impl App {
    fn progress(&self, task: &Task<'_>, row: &Trial) -> Result<(), Verdict> {
        if let Some((run, index)) = task.slot {
            self.change(|c| {
                c.runs[run].rows[index] = row.clone();
                Ok(())
            })
            .map_err(Verdict::Error)?;
        }
        Ok(())
    }

    async fn solve(
        &self,
        task: &Task<'_>,
        row: &mut Trial,
        session: &Session,
        config: &SessionConfig,
    ) -> Result<Verdict, Verdict> {
        session.configure(config).await.map_err(fault)?;
        self.progress(task, row)?;
        let mut answer = String::new();
        for (i, prompt) in task.prompts.iter().enumerate() {
            if self.stopping() {
                return Err(Verdict::Cancelled);
            }
            let message = Message::new(format!("input-{i}"), prompt);
            let response = session.send(&message);
            tokio::pin!(response);
            let mut cancelled = false;
            let result = loop {
                tokio::select! {
                    r=&mut response=>break r.map_err(fault)?,
                    _=tokio::time::sleep(Duration::from_millis(350)),if !cancelled=>{
                        if self.stopping(){cancelled=session.interrupt(&message.request_id).await.is_ok();}
                    }
                }
            };
            let output = result.output;
            answer = output.answer;
            row.turns.push(Turn {
                model: output.model,
                answer: answer.chars().take(8000).collect(),
                duration_ms: output.duration_ms,
                usage: output.usage,
            });
            self.progress(task, row)?;
        }
        if self.stopping() {
            return Err(Verdict::Cancelled);
        }
        let Some(judge) = task.judge else {
            if answer.trim().is_empty() || answer.len() > 16000 || answer.chars().count() > 8000 {
                return Err(Verdict::Error("改进方案为空或超过指令长度限制".into()));
            }
            return Ok(Verdict::Passed);
        };
        if let Some(cmd) = judge.command() {
            // Collect a bounded preview in the sandbox. Do not follow an
            // agent-provided path on the host.
            let source = session
                .environment()
                .exec(
                    "test -f solution.mjs && test ! -L solution.mjs && head -c 7200 solution.mjs"
                        .into(),
                )
                .await
                .map_err(fault)?;
            if source.exit_code == 0 {
                row.solution = Some(source.stdout);
            }
            let output = session.environment().exec(cmd).await.map_err(fault)?;
            Ok(judge.code(output.exit_code, &output.stdout))
        } else {
            Ok(judge.answer(&answer))
        }
    }

    async fn execute(&self, task: &Task<'_>, row: &mut Trial) -> Result<Verdict, Verdict> {
        let config = self
            .configs
            .get(&task.spec.adapter)
            .ok_or_else(|| Verdict::Error("执行器未配置".into()))?;
        let id = register(&self.client, task.spec, row.agent, task.judge.is_none())
            .await
            .map_err(fault)?;
        let key = Uuid::new_v4().to_string();
        let path: PathBuf = self.root.join("work").join(&key);
        let settings = workspace(&path, task, config)?;
        let doctor = self.client.doctor(&id, &settings).await.map_err(fault)?;
        if !doctor.passed() {
            let failed: Vec<_> = doctor
                .checks
                .iter()
                .filter(|c| c.status == managed_agents_sdk::sessions::CheckStatus::Failed)
                .map(|c| format!("{:?}", c.kind))
                .collect();
            return Err(Verdict::Error(format!(
                "环境预检失败 {}",
                failed.join(", ")
            )));
        }
        let session = self
            .client
            .session(&SessionInput {
                agent_id: id,
                request_id: key,
            })
            .await
            .map_err(fault)?;
        row.session = Some(session.id);
        let outcome = self.solve(task, row, &session, &settings).await;
        row.tool_calls = tools(&session).await.ok();
        row.cleanup_error = session.close().await.is_err();
        outcome
    }

    async fn trial(&self, task: Task<'_>, mut row: Trial) -> Trial {
        let start = Instant::now();
        let outcome = self.execute(&task, &mut row).await;
        row.verdict = Some(outcome.unwrap_or_else(|v| v));
        row.elapsed_ms = u64::try_from(start.elapsed().as_millis()).ok();
        row
    }
}

async fn run_job(app: &App, run: usize, prompt: Option<String>) -> Result<(), String> {
    let snapshot = app.read()?;
    let job = snapshot.job.as_ref().ok_or("缺少测评任务")?;
    if let Some(agent) = job.improve {
        let spec = &snapshot.agents[agent];
        let messages = [prompt.ok_or("缺少改进请求")?];
        let trial = app
            .trial(
                Task {
                    spec,
                    prompts: &messages,
                    judge: None,
                    slot: None,
                },
                Trial {
                    agent,
                    ..Default::default()
                },
            )
            .await;
        return app.change(|c| {
            let mut candidate = None;
            if trial.verdict.as_ref().is_some_and(Verdict::passed)
                && !c.job.as_ref().is_some_and(|j| j.cancel)
            {
                let input = trial.turns.last().ok_or("没有返回新指令")?;
                let next = AgentSpec {
                    name: format!(
                        "{} · RSI v{}",
                        spec.name.chars().take(50).collect::<String>(),
                        c.agents.len() + 1
                    ),
                    instructions: input.answer.clone(),
                    ..spec.clone()
                };
                next.validate()?;
                candidate = Some(c.agents.len());
                c.agents.push(next);
            }
            c.runs[run].proposals.push(Proposal {
                from: agent,
                candidate,
                trial,
            });
            c.job = None;
            Ok(())
        });
    }
    let r = &snapshot.runs[run];
    let suite = &snapshot.suites[r.suite];
    for (i, row) in r.rows.iter().enumerate() {
        if app.stopping() {
            break;
        }
        let case = &suite.cases[row.case];
        let result = app
            .trial(
                Task {
                    spec: &snapshot.agents[row.agent],
                    prompts: &case.messages,
                    judge: Some(&case.judge),
                    slot: Some((run, i)),
                },
                row.clone(),
            )
            .await;
        app.change(|c| {
            c.runs[run].rows[i] = result;
            Ok(())
        })?;
    }
    app.change(|c| {
        c.runs[run].status = if c.job.as_ref().is_some_and(|j| j.cancel) {
            "stopped"
        } else {
            "completed"
        }
        .into();
        c.job = None;
        Ok(())
    })
}

pub fn launch(app: Shared, run: usize, prompt: Option<String>) {
    tokio::spawn(async move {
        let worker = app.clone();
        let result = tokio::spawn(async move { run_job(&worker, run, prompt).await }).await;
        if !matches!(result, Ok(Ok(()))) {
            eprintln!("evaluation {} interrupted", run + 1);
            let _ = app.change(|c| {
                c.recover();
                Ok(())
            });
        }
    });
}
