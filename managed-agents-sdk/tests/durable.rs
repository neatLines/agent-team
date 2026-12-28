use managed_agents_sdk::sessions::*;
use std::time::Duration;

async fn open(client: &Client, key: &str) -> Session {
    client
        .register(&Agent {
            id: "writer".into(),
        })
        .await
        .unwrap();
    client
        .session(&SessionInput {
            agent_id: "writer".into(),
            request_id: key.into(),
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn snapshot_is_per_session_and_refresh_is_explicit() {
    let client = Client::in_memory().unwrap();
    let a = open(&client, "a").await;
    client
        .configure(
            "writer",
            &Profile {
                model: "other".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let b = open(&client, "b").await;
    assert_eq!(open(&client, "a").await.profile().unwrap().model, "");
    assert_eq!(b.profile().unwrap().model, "other");
    a.refresh_profile().await.unwrap();
    assert_eq!(a.profile().unwrap().model, "other");
    assert_eq!(a.events().await.unwrap().len(), 2);
    a.close().await.unwrap();
    a.close().await.unwrap();
    assert_eq!(
        a.events().await.unwrap().last().unwrap().kind,
        EventKind::Closed
    );
    assert_eq!(b.events().await.unwrap().len(), 1);
}

#[tokio::test]
async fn preflight_failure_is_queryable_and_does_not_reexecute() {
    let client = Client::in_memory().unwrap();
    let s = open(&client, "c").await;
    let first = s.events().await.unwrap().remove(0);
    let mut feed = s.subscribe(Some(first.id)).unwrap();
    let msg = Message::new("input", "look");
    let receipt = s.submit(&msg).await.unwrap();
    assert_eq!(receipt.request_id, "input");
    let event = tokio::time::timeout(Duration::from_secs(3), feed.recv())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(event.kind, EventKind::Message);
    let mut stream = s.send_stream(&msg).await.unwrap();
    while stream.recv().await.is_some() {}
    assert_eq!(s.status("input").unwrap().status, "failed");
    assert_eq!(s.submit(&msg).await.unwrap(), receipt);
    assert_eq!(s.interrupt("input").await, Err(Error::Conflict));
    assert_eq!(
        s.submit(&Message::new("input", "other")).await,
        Err(Error::Conflict)
    );
    let history = s.events_after(Some(first.id)).await.unwrap();
    assert_eq!(
        history
            .iter()
            .filter(|e| e.kind == EventKind::Message)
            .count(),
        1
    );
    assert_eq!(history.last().unwrap().kind, EventKind::Failed);
    assert!(
        s.events_after(Some(history.last().unwrap().id))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn cursor_survives_pages_reconnect_and_close() {
    let c = Client::in_memory().unwrap();
    let s = open(&c, "watch").await;
    let other = open(&c, "other").await;
    for n in 0..105 {
        s.configure(&SessionConfig {
            instructions: format!("v{n}"),
            ..Default::default()
        })
        .await
        .unwrap();
        other
            .configure(&SessionConfig {
                instructions: format!("v{n}"),
                ..Default::default()
            })
            .await
            .unwrap();
    }
    let page = s.events().await.unwrap();
    assert_eq!(page.len(), 100);
    let last = page.last().unwrap().id;
    let mut sub = s.subscribe(Some(last)).unwrap();
    s.close().await.unwrap();
    let mut seen = vec![];
    while let Some(event) = tokio::time::timeout(Duration::from_secs(2), sub.recv())
        .await
        .unwrap()
    {
        let event = event.unwrap();
        assert_eq!(event.session_id, s.id);
        seen.push(event);
    }
    assert_eq!(seen, s.events_after(Some(last)).await.unwrap());
    assert_eq!(seen.len(), 7);
    assert_eq!(seen.last().unwrap().kind, EventKind::Closed);
    let mut tail = s.subscribe(seen.last().map(|e| e.id)).unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(2), tail.recv())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn disabling_is_live_even_when_profile_is_pinned() {
    let c = Client::in_memory().unwrap();
    let s = open(&c, "policy").await;
    c.configure(
        "writer",
        &Profile {
            disabled: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        s.submit(&Message::new("blocked", "question")).await,
        Err(Error::Forbidden)
    );
    assert_eq!(s.events().await.unwrap().len(), 1);
}
