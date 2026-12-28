use managed_agents_sdk::{McpServer, sessions::*};
use std::path::PathBuf;

fn open(images: &[&str]) -> (Client, PathBuf) {
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&root).unwrap();
    let client = Client::open_with_config(
        root.join("db"),
        RuntimeConfig {
            images: images
                .iter()
                .map(|id| (id.to_string(), "example/image:1".to_owned()))
                .collect(),
            bindings: root.join("bindings"),
            timeout_seconds: Some(60),
            ..Default::default()
        },
    )
    .unwrap();
    (client, root)
}

async fn session(c: &Client) -> Session {
    c.register(&Agent { id: "agent".into() }).await.unwrap();
    c.session(&SessionInput {
        agent_id: "agent".into(),
        request_id: "case".into(),
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn planning_is_offline_pinned_and_safe_to_log() {
    let (c, root) = open(&["codex", "dsh", "mcode"]);
    let s = session(&c).await;
    let cfg = SessionConfig {
        instructions: "private-instruction".into(),
        mcp_servers: vec![McpServer {
            name: "tools".into(),
            url: "https://example.com/mcp?token=private-token".into(),
            headers: [("Authorization".into(), "private-key".into())].into(),
        }],
        ..Default::default()
    };
    s.configure(&cfg).await.unwrap();
    let before = s.events().await.unwrap();
    c.configure(
        "agent",
        &Profile {
            adapter: Some("dsh".into()),
            timeout_seconds: Some(20),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let p = s.plan().unwrap();
    assert_eq!(p.adapter, "codex");
    assert_eq!(p.capabilities.steering, Support::Negotiated);
    assert_eq!(p.timeout_seconds, Some(60));
    assert!(!format!("{p:?}").contains("private"));
    assert!(!serde_json::to_string(&p).unwrap().contains("private"));
    let p = c.plan("agent", &cfg).unwrap();
    assert_eq!(p.capabilities.steering, Support::Unsupported);
    assert_eq!(p.timeout_seconds, Some(20));
    assert_eq!(capabilities("mcode").unwrap().steering, Support::Supported);
    assert!(capabilities("missing").is_none());
    assert!(!root.join("bindings").exists());
    assert_eq!(s.events().await.unwrap(), before);
    c.configure(
        "agent",
        &Profile {
            disabled: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(s.plan().unwrap_err(), Error::Forbidden);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn rejects_conflicting_mounts_and_malformed_mcp_before_adx() {
    let (c, root) = open(&["codex"]);
    let s = session(&c).await;
    let mut cfg = SessionConfig::default();
    for target in [
        "/agent-state",
        "/agent-state/home",
        "/tmp/../work",
        "/run/secrets/not-valid",
    ] {
        cfg.workspace.mounts = vec![Mount {
            source: "/example".into(),
            target: target.into(),
            readonly: true,
        }];
        assert_eq!(
            c.plan("agent", &cfg).unwrap_err(),
            Error::Configuration(ConfigIssue::Workspace)
        );
    }
    cfg.workspace.mounts.clear();
    cfg.mcp_servers.push(McpServer {
        name: "x".into(),
        url: "file:///tmp/bad".into(),
        headers: Default::default(),
    });
    assert_eq!(
        c.plan("agent", &cfg).unwrap_err(),
        Error::Configuration(ConfigIssue::Mcp)
    );
    assert_eq!(s.events().await.unwrap().len(), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn rejected_configuration_has_a_durable_diagnostic() {
    let (c, root) = open(&[]);
    let s = session(&c).await;
    let err = Error::Configuration(ConfigIssue::Image);
    assert_eq!(s.plan().unwrap_err(), err);
    assert_eq!(
        s.send(&Message::new("first", "hello")).await.unwrap_err(),
        err
    );
    assert_eq!(s.result("first").unwrap_err(), err);
    let last = s.events().await.unwrap().pop().unwrap();
    assert_eq!(last.kind, EventKind::Failed);
    assert_eq!(last.data["issue"], "image");
    assert_eq!(last.data["reason"], "before_prompt");
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn doctor_checks_local_inputs_without_dispatching_a_message() {
    let (c, root) = open(&["codex"]);
    let s = session(&c).await;
    s.configure(&SessionConfig {
        workspace: WorkspaceSpec {
            mounts: vec![Mount {
                source: root.join("missing").display().to_string(),
                target: "/harness-config".into(),
                readonly: false,
            }],
            ..Default::default()
        },
        ..Default::default()
    })
    .await
    .unwrap();
    let report = s.doctor().await.unwrap();
    assert!(!report.passed());
    assert!(
        report
            .checks
            .iter()
            .any(|ch| ch.kind == CheckKind::MountSource && ch.status == CheckStatus::Failed)
    );
    assert!(!root.join("bindings").exists());
    assert_eq!(s.events().await.unwrap().len(), 2);
    std::fs::remove_dir_all(root).unwrap();
}
