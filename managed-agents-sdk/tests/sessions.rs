use managed_agents_sdk::sessions::{
    Agent, Client, Profile, RuntimeConfig, SessionConfig, SessionInput,
};

#[tokio::test]
async fn persistent_session_without_team_or_model() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("sessions.db");
    let input = SessionInput {
        request_id: "project/1".into(),
        agent_id: "writer".into(),
    };
    let config = SessionConfig {
        instructions: "Write concise answers".into(),
        ..Default::default()
    };
    let id = {
        let client = Client::open_with_config(&path, RuntimeConfig::default()).unwrap();
        let agent = client
            .register(&Agent {
                id: input.agent_id.clone(),
            })
            .await
            .unwrap();
        client
            .configure(
                &agent.id,
                &Profile {
                    adapter: Some("codex".into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        let session = client.session(&input).await.unwrap();
        session.configure(&config).await.unwrap();
        session.id
    };
    let client = Client::open(&path).unwrap();
    let session = client.session(&input).await.unwrap();
    assert_eq!(session.id, id);
    assert_eq!(client.get_session(id).unwrap().config().unwrap(), config);
    assert_eq!(
        client.profile("writer").await.unwrap().adapter.as_deref(),
        Some("codex")
    );
    assert_eq!(session.events().await.unwrap().len(), 2);
    session.close().await.unwrap();
    drop(session);
    drop(client);
    std::fs::remove_dir_all(dir).unwrap();
}
