//! Start "worker" under its own supervisor. "submit" may exit immediately;
//! "wait" and "cancel" use the saved session key and never resend the prompt.
use managed_agents_sdk::{PermissionPolicy, sessions::*};
use std::{env, fs, path::PathBuf};

#[tokio::main]
async fn main() -> managed_agents_sdk::Result<()> {
    let mut args = env::args().skip(1);
    let mode = args
        .next()
        .ok_or("expected worker, submit, wait, or cancel")?;
    let root = PathBuf::from(env::var("SESSION_STATE_DIR")?);
    fs::create_dir_all(&root)?;
    let root = root.canonicalize()?;
    let path = root.join("durable.db");
    let adapter = env::var("ACP_ADAPTER").unwrap_or_else(|_| "codex".into());
    let runtime = RuntimeConfig {
        images: [(adapter.clone(), env::var("ACP_IMAGE")?)].into(),
        bindings: root.join("durable-bindings"),
        permission: PermissionPolicy::TrustedSandbox,
        proxy: env::var("MANAGED_AGENTS_PROXY").ok(),
        ..Default::default()
    };
    if mode == "worker" {
        let concurrency = args.next().map(|v| v.parse()).transpose()?.unwrap_or(2);
        RunWorker::open(path, runtime)?.serve(concurrency).await?;
        return Ok(());
    }
    let client = Client::open_with_config(path, runtime)?;
    if mode == "submit" {
        let prompt = args.next().ok_or("expected a prompt")?;
        let id = uuid::Uuid::new_v4().to_string();
        let work = root.join(&id);
        fs::create_dir(&work)?;
        let agent = client
            .register(&Agent {
                id: "durable".into(),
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
        let session = client
            .session(&SessionInput {
                agent_id: agent.id,
                request_id: id,
            })
            .await?;
        session
            .configure(&SessionConfig {
                workspace: WorkspaceSpec {
                    cwd: "/work".into(),
                    mounts: vec![
                        config_mount(&adapter, env::var("ACP_CONFIG_PATH")?)
                            .ok_or("invalid adapter")?,
                        Mount {
                            source: work.to_string_lossy().into_owned(),
                            target: "/work".into(),
                            readonly: false,
                        },
                    ],
                },
                ..Default::default()
            })
            .await?;
        let run = session.enqueue(&Message::new("task", prompt)).await?;
        println!("{}", run.receipt().session_id);
        return Ok(());
    }
    let id = args.next().ok_or("expected session id")?.parse()?;
    let session = client.get_session(id)?;
    let run = session.get_run("task")?;
    match mode.as_str() {
        "cancel" => run.cancel().await?,
        "wait" => {
            let result = run.wait().await;
            if let Ok(reply) = &result {
                println!("{}", reply.output.answer);
            }
            if !matches!(result, Err(Error::Unknown)) {
                session.close().await?;
            }
            result?;
        }
        _ => return Err("expected worker, submit, wait, or cancel".into()),
    }
    Ok(())
}
