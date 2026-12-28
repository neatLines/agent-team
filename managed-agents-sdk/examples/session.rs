//! An embedded application, with no Team dependency. Use --check to stop before inference.
use managed_agents_sdk::sessions::{
    Agent, Client, EventKind, Message, Profile, RuntimeConfig, SessionConfig, SessionInput,
    WorkspaceSpec, config_mount,
};
use std::{env, path::PathBuf};

#[tokio::main]
async fn main() -> managed_agents_sdk::Result<()> {
    let adapter = env::var("ACP_ADAPTER").unwrap_or_else(|_| "codex".into());
    let state = PathBuf::from(env::var("SESSION_STATE_DIR")?);
    std::fs::create_dir_all(&state)?;
    let client = Client::open_with_config(
        state.join("sessions.db"),
        RuntimeConfig {
            images: [(adapter.clone(), env::var("ACP_IMAGE")?)].into(),
            permission: managed_agents_sdk::PermissionPolicy::TrustedSandbox,
            bindings: state.join("bindings"),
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
            &Profile {
                adapter: Some(adapter.clone()),
                model: env::var("ACP_MODEL").unwrap_or_default(),
                ..Default::default()
            },
        )
        .await?;
    let config = SessionConfig {
        workspace: WorkspaceSpec {
            mounts: vec![
                config_mount(&adapter, env::var("ACP_CONFIG_PATH")?).ok_or("unknown adapter")?,
            ],
            ..Default::default()
        },
        ..Default::default()
    };
    let plan = client.plan(&agent.id, &config)?;
    println!("Adapter {} supports {:?}", plan.adapter, plan.capabilities);
    let report = client.doctor(&agent.id, &config).await?;
    for check in &report.checks {
        println!("{check:?}");
    }
    if !report.passed() {
        return Err("preflight failed".into());
    }
    if env::args().any(|a| a == "--check") {
        return Ok(());
    }

    let session = client
        .session(&SessionInput {
            request_id: uuid::Uuid::new_v4().to_string(),
            agent_id: agent.id,
        })
        .await?;
    let replies=async {
        session.configure(&config).await?;
        // Follow the first input without sending it again when the response is lost.
        let receipt=session.submit(&Message::new(
            "first","Execute the shell command printf READY once. Remember the label maple-72. Reply only READY.",
        )).await?;
        let mut feed=session.subscribe(None)?;
        while let Some(event)=feed.recv().await{
            let e=event?;
            if e.request_id.as_deref()!=Some(&receipt.request_id){continue}
            println!("{} {:?}",e.id,e.kind);
            if matches!(e.kind,EventKind::Completed|EventKind::Failed|EventKind::Cancelled|EventKind::Unknown|EventKind::TimedOut){break}
        }
        drop(feed);
        let first=session.result(&receipt.request_id)?;
        println!("{} {:?} {:?}",first.output.answer,first.output.stop_reason,first.output.usage);
        let next=session.send(&Message::new(
            "second","What was the label? Reply only with the label.",
        )).await?;
        println!("{} in {:?} ms",next.output.answer,next.output.duration_ms);
        managed_agents_sdk::Result::Ok(())
    }.await;
    let cleanup = session.close().await;
    replies?;
    cleanup?;
    Ok(())
}
