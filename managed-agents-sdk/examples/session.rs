//! Two real turns in a disposable ADX environment, without a Team server.
use managed_agents_sdk::sessions::{
    Agent, Client, Message, Mount, RuntimeConfig, SessionConfig, SessionInput, WorkspaceSpec,
};
use std::{env, path::PathBuf};
#[tokio::main]
async fn main() -> managed_agents_sdk::Result<()> {
    let state = PathBuf::from(env::var("SESSION_STATE_DIR")?);
    std::fs::create_dir_all(&state)?;
    let client = Client::open_with_config(
        state.join("sessions.db"),
        RuntimeConfig {
            images: [("pi".into(), env::var("PI_IMAGE")?)].into(),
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
    let session = client
        .session(&SessionInput {
            request_id: uuid::Uuid::new_v4().to_string(),
            agent_id: agent.id,
        })
        .await?;
    session
        .configure(&SessionConfig {
            workspace: WorkspaceSpec {
                mounts: vec![Mount {
                    source: env::var("PI_CONFIG_PATH")?,
                    target: "/harness-config".into(),
                    readonly: true,
                }],
                ..Default::default()
            },
            ..Default::default()
        })
        .await?;
    let replies = async {
        let first = session
            .send(&Message::new(
                "first",
                "Remember the label maple-72. Reply only READY.",
            ))
            .await?;
        println!("{}", first.output.answer);
        let next = session
            .send(&Message::new(
                "second",
                "What was the label? Reply only with the label.",
            ))
            .await?;
        println!("{}", next.output.answer);
        managed_agents_sdk::Result::Ok(())
    }
    .await;
    let cleanup = session.close().await;
    replies?;
    cleanup?;
    Ok(())
}
