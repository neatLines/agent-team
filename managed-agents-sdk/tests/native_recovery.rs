//! Opt-in real model check. Only the freshly created binding directory is released.
use managed_agents_sdk::sessions::{
    Agent, Client, Message, RuntimeConfig, SessionConfig, SessionInput, WorkspaceSpec, config_mount,
};
use std::{env, path::PathBuf};
#[tokio::test]
#[ignore = "requires ADX, an ACP image, a model login and an authorized temporary mount root"]
async fn native_cancel_and_recreate() -> managed_agents_sdk::Result<()> {
    let adapter = env::var("ACP_ADAPTER").unwrap_or_else(|_| "codex".into());
    let state = PathBuf::from(env::var("SDK_STATE_ROOT")?).join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&state)?;
    println!("test state {}", state.display());
    let client = Client::open_with_config(
        state.join("sessions.db"),
        RuntimeConfig {
            images: [(adapter.clone(), env::var("ACP_IMAGE")?)].into(),
            permission: managed_agents_sdk::PermissionPolicy::TrustedSandbox,
            bindings: state.join("bindings"),
            timeout_seconds: Some(180),
            proxy: env::var("MANAGED_AGENTS_PROXY").ok(),
            ..Default::default()
        },
    )?;
    let agent = client
        .register(&Agent {
            id: "writer".into(),
        })
        .await?;
    client
        .configure(
            &agent.id,
            &managed_agents_sdk::sessions::Profile {
                adapter: Some(adapter.clone()),
                model: env::var("ACP_MODEL").unwrap_or_default(),
                ..Default::default()
            },
        )
        .await?;
    let session = client
        .session(&SessionInput {
            request_id: uuid::Uuid::new_v4().to_string(),
            agent_id: agent.id,
        })
        .await?;
    session
        .configure(&SessionConfig {
            workspace: WorkspaceSpec {
                mounts: vec![
                    config_mount(&adapter, env::var("ACP_CONFIG_PATH")?)
                        .ok_or("unknown adapter")?,
                ],
                ..Default::default()
            },
            ..Default::default()
        })
        .await?;
    let replies = async {
        use managed_agents_sdk::sessions::EventKind;
        let report = session.doctor().await?;
        if !report.passed() {
            return Err(format!("preflight checks failed: {:?}", report.checks).into());
        }
        println!("preflight passed");
        let label = uuid::Uuid::new_v4().simple().to_string()[..10].to_owned();
        let first = session
            .send(&Message::new(
                "first",
                format!("Remember label {label} without tools or files. Say only READY."),
            ))
            .await?;
        if session.result("first")? != first || first.output.duration_ms.is_none() {
            return Err("missing durable structured result".into());
        }
        println!("seed completed");
        let mut events = session.subscribe(None)?;
        session
            .submit(&Message::new(
                "second",
                "Run sleep 20 in your shell exactly once. Reply only FINISHED afterwards.",
            ))
            .await?;
        let mut stopped = false;
        while let Some(event) = events.recv().await {
            let e = event?;
            if e.request_id.as_deref() != Some("second") {
                continue;
            }
            println!("event {:?}", e.kind);
            match e.kind {
                EventKind::Tool if !stopped => {
                    session.interrupt("second").await?;
                    stopped = true;
                }
                EventKind::Cancelled
                | EventKind::Completed
                | EventKind::Unknown
                | EventKind::Failed
                | EventKind::TimedOut => break,
                _ => {}
            }
        }
        drop(events);
        let status = session.status("second")?.status;
        println!("stop {status}");
        let dir = state.join("bindings");
        tokio::task::spawn_blocking(move || managed_agents_sdk::sessions::release_all(&dir))
            .await??;
        let next = session
            .send(&Message::new(
                "third",
                "What was the label? Reply only with the label without using tools.",
            ))
            .await?;
        println!(
            "new environment remembers={}",
            next.output.answer.contains(&label)
        );
        let history = session.events().await?;
        let confirmed = history.iter().any(|e| {
            e.request_id.as_deref() == Some("second")
                && e.kind == EventKind::Cancelled
                && e.data["cancel_confirmed"] == true
        });
        let resumed = history.iter().any(|e| {
            e.request_id.as_deref() == Some("third") && e.kind == EventKind::ContextResumed
        });
        let recreated = history.iter().any(|e| {
            e.request_id.as_deref() == Some("third")
                && e.kind == EventKind::EnvironmentReady
                && e.data["reused"] == false
        });
        let negotiated = history.iter().any(|e| {
            e.request_id.as_deref() == Some("third")
                && e.kind == EventKind::Capabilities
                && e.data["resume"] == true
        });
        if !negotiated
            || !stopped
            || !confirmed
            || !resumed
            || !recreated
            || status != "cancelled"
            || !next.output.answer.contains(&label)
        {
            return Err("continuity failed".into());
        }
        managed_agents_sdk::Result::Ok(())
    }
    .await;
    let cleanup = session.close().await;
    replies?;
    cleanup?;
    drop(session);
    drop(client);
    std::fs::remove_dir_all(state)?;
    Ok(())
}
