use super::*;
use crate::McpServer;

async fn setup(c: &Client) -> Session {
    let a = c.register(&Agent { id: "a".into() }).await.unwrap();
    c.session(&SessionInput {
        agent_id: a.id,
        request_id: "s".into(),
    })
    .await
    .unwrap()
}

fn input(s: &Session, id: &str) -> RunInput {
    s.input(&Message::new(id, "question")).unwrap()
}

fn confirmed(cancelled: bool, checkpoint: Option<Checkpoint>) -> Outcome {
    let mut reply = crate::Reply::default();
    if cancelled {
        reply.stop_reason = StopReason::Cancelled;
    }
    reply.answer = "answer".into();
    reply.model = "model".into();
    Outcome::Confirmed(Box::new(reply), checkpoint)
}

#[tokio::test]
async fn cancel_ack_and_completion_race_do_not_corrupt_history() {
    let c = Client::in_memory().unwrap();
    let s = setup(&c).await;
    let (_, job) = admit(&c.db, s.id, &input(&s, "a")).unwrap();
    s.interrupt("a").await.unwrap();
    job.unwrap().finish(&c.db, confirmed(false, None)).unwrap();
    assert_eq!(s.status("a").unwrap().status, "done");
    let (_, job) = admit(&c.db, s.id, &input(&s, "b")).unwrap();
    assert_eq!(s.interrupt("a").await, Err(Error::Conflict));
    assert_eq!(s.status("b").unwrap().status, "pending");
    s.interrupt("b").await.unwrap();
    assert_eq!(
        job.unwrap().finish(&c.db, Outcome::Error(Error::Unknown)),
        Err(Error::Unknown)
    );
    assert_eq!(s.status("b").unwrap().status, "unknown");
    assert_eq!(
        s.send(&Message::new("b", "question")).await,
        Err(Error::Unknown)
    );
    assert_eq!(
        s.events().await.unwrap().last().unwrap().kind,
        EventKind::Unknown
    );
}

#[tokio::test]
async fn restart_marks_ambiguous_once_and_does_not_resubmit() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("sessions.db");
    {
        let c = Client::open(&path).unwrap();
        let s = setup(&c).await;
        admit(&c.db, s.id, &input(&s, "x")).unwrap();
    }
    for _ in 0..2 {
        let c = Client::open(&path).unwrap();
        let s = setup(&c).await;
        assert_eq!(s.status("x").unwrap().status, "unknown");
        let (_, job) = admit(&c.db, s.id, &input(&s, "x")).unwrap();
        assert!(job.is_none());
        let events = s.events().await.unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|e| e.kind == EventKind::Unknown)
                .count(),
            1
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn retries_exclude_rotated_credentials_but_detect_different_content() {
    let c = Client::in_memory().unwrap();
    let s = setup(&c).await;
    for key in ["private1", "private2"] {
        s.configure(&SessionConfig {
            mcp_servers: vec![McpServer {
                name: "tools".into(),
                url: "http://local/mcp".into(),
                headers: [("Auth".into(), key.into())].into(),
            }],
            ..Default::default()
        })
        .await
        .unwrap();
        let (_, job) = admit(&c.db, s.id, &input(&s, "x")).unwrap();
        assert_eq!(job.is_some(), key == "private1");
        if let Some(j) = job {
            j.finish(&c.db, confirmed(false, None)).unwrap();
        }
    }
    let old = s.send(&Message::new("x", "question")).await.unwrap();
    assert_eq!(old.output.answer, "answer");
    assert!(
        !serde_json::to_string(&s.events().await.unwrap())
            .unwrap()
            .contains("private")
    );
    assert_eq!(
        s.send(&Message::new("x", "edit")).await,
        Err(Error::Conflict)
    );
}

#[tokio::test]
async fn native_resume_requires_confirmed_state_and_matching_storage() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let c = Client::open_with_config(
        dir.with_extension("db"),
        RuntimeConfig {
            native_root: Some(dir.clone()),
            ..Default::default()
        },
    )
    .unwrap();
    let s = setup(&c).await;
    s.configure(&SessionConfig {
        instructions: "welcome".into(),
        ..Default::default()
    })
    .await
    .unwrap();
    let key = c.session_env(s.id).unwrap();
    let prepare = |job: &Execution| {
        Native::prepare(
            &c.db.runtime,
            &key,
            &mut WorkspaceSpec::default(),
            job.prior.as_ref(),
            &job.profile,
            &job.input.context,
            "question",
        )
    };
    let first = admit(&c.db, s.id, &input(&s, "first")).unwrap().1.unwrap();
    let native = prepare(&first).unwrap();
    assert_eq!(native.prompt, "welcome\n\nquestion");
    native.ready(&c.db, s.id, "first", "abc".into()).unwrap();
    s.interrupt("first").await.unwrap();
    let cp = native.confirm("abc".into()).unwrap();
    assert_eq!(
        first.finish(&c.db, confirmed(true, Some(cp))),
        Err(Error::Cancelled)
    );
    let next = admit(&c.db, s.id, &input(&s, "next")).unwrap().1.unwrap();
    let resumed = prepare(&next).unwrap();
    assert_eq!(resumed.home, native.home);
    assert_eq!(resumed.session.as_deref(), Some("abc"));
    assert_eq!(resumed.prompt, "question");
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(matches!(prepare(&next), Err(Error::RecoveryRequired)));
    assert_eq!(
        next.finish(&c.db, Outcome::Error(Error::RecoveryRequired)),
        Err(Error::RecoveryRequired)
    );
    s.reset_context().unwrap();
    let fresh = admit(&c.db, s.id, &input(&s, "reset")).unwrap().1.unwrap();
    let new = prepare(&fresh).unwrap();
    assert!(new.session.is_none());
    assert_eq!(new.prompt, "welcome\n\nquestion");
    new.ready(&c.db, s.id, "reset", "def".into()).unwrap();
    assert_eq!(
        fresh.finish(&c.db, Outcome::Error(Error::Unknown)),
        Err(Error::Unknown)
    );
    let dirty = admit(&c.db, s.id, &input(&s, "dirty")).unwrap().1.unwrap();
    assert!(matches!(prepare(&dirty), Err(Error::RecoveryRequired)));
    std::fs::remove_dir_all(&dir).unwrap();
    std::fs::remove_file(dir.with_extension("db")).unwrap();
    std::fs::remove_file(dir.with_extension("db.lock")).unwrap();
}

#[tokio::test]
async fn durable_output_survives_config_changes_and_preserves_missing_usage() {
    let c = Client::in_memory().unwrap();
    let s = setup(&c).await;
    let job = admit(&c.db, s.id, &input(&s, "x")).unwrap().1.unwrap();
    assert_eq!(s.result("x"), Err(Error::Conflict));
    let Outcome::Confirmed(mut r, cp) = confirmed(false, None) else {
        unreachable!()
    };
    r.usage.output_tokens = Some(0);
    let result = job.finish(&c.db, Outcome::Confirmed(r, cp)).unwrap();
    assert_eq!(result.output.usage.input_tokens, None);
    assert_eq!(result.output.usage.output_tokens, Some(0));
    assert_eq!(result.output.stop_reason, StopReason::EndTurn);
    assert!(result.output.duration_ms.is_some());
    s.configure(&SessionConfig {
        instructions: "new instructions".into(),
        ..Default::default()
    })
    .await
    .unwrap();
    assert_eq!(s.result("x").unwrap(), result);
    assert_eq!(s.result("missing"), Err(Error::NotFound));
    let job = admit(&c.db, s.id, &input(&s, "y")).unwrap().1.unwrap();
    let Outcome::Confirmed(mut r, cp) = confirmed(false, None) else {
        unreachable!()
    };
    r.stop_reason = StopReason::MaxTokens;
    let expected = Err(Error::Stopped(StopReason::MaxTokens));
    assert_eq!(job.finish(&c.db, Outcome::Confirmed(r, cp)), expected);
    assert_eq!(s.result("y"), expected);
    let event = s.events().await.unwrap().pop().unwrap();
    assert_eq!(event.kind, EventKind::Failed);
    assert_eq!(event.data["stop_reason"], "max_tokens");
}

#[tokio::test]
async fn transport_failure_preserves_checkpoint_not_answer_and_never_replays() {
    let c = Client::in_memory().unwrap();
    let s = setup(&c).await;
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let rt = RuntimeConfig {
        native_root: Some(dir.clone()),
        ..Default::default()
    };
    let job = admit(&c.db, s.id, &input(&s, "first")).unwrap().1.unwrap();
    let profile = Profile {
        adapter: Some("dsh".into()),
        ..Default::default()
    };
    let n = Native::prepare(
        &rt,
        &job.key,
        &mut WorkspaceSpec::default(),
        None,
        &profile,
        &job.input.context,
        "question",
    )
    .unwrap();
    n.ready(&c.db, s.id, "first", "native".into()).unwrap();
    let cp = n.confirm("native".into()).unwrap();
    assert_eq!(
        job.finish(&c.db, Outcome::Transport(cp)),
        Err(Error::ModelTransport)
    );
    assert_eq!(s.result("first"), Err(Error::ModelTransport));
    assert_eq!(
        s.send(&Message::new("first", "question")).await,
        Err(Error::ModelTransport)
    );
    let status = s.status("first").unwrap();
    assert_eq!(status.status, "failed");
    assert_eq!(status.reason.as_deref(), Some("model_transport"));
    let event = s.events().await.unwrap().pop().unwrap();
    assert_eq!(event.kind, EventKind::Failed);
    assert_eq!(event.data, json!({"reason":"model_transport"}));
    let next = admit(&c.db, s.id, &input(&s, "next")).unwrap().1.unwrap();
    let resumed = Native::prepare(
        &rt,
        &next.key,
        &mut WorkspaceSpec::default(),
        next.prior.as_ref(),
        &profile,
        &next.input.context,
        "next",
    )
    .unwrap();
    assert_eq!(resumed.session.as_deref(), Some("native"));
    assert_eq!(resumed.prompt, "next");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn worker_retains_claim_across_application_restart_and_publishes_once() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("db");
    let worker = RunWorker::open(&path, RuntimeConfig::default()).unwrap();
    assert!(RunWorker::open(&path, RuntimeConfig::default()).is_err());
    let receipt = {
        let c = Client::open(&path).unwrap();
        let s = setup(&c).await;
        s.enqueue(&Message::new("job", "work"))
            .await
            .unwrap()
            .receipt()
    };
    let job = claim(&worker.db).unwrap().unwrap();
    assert!(claim(&worker.db).unwrap().is_none());
    {
        let app = Client::open(&path).unwrap();
        let r = app.get_run(&receipt).unwrap();
        assert_eq!(r.status().unwrap().status, "pending");
        assert_eq!(
            r.wait_timeout(std::time::Duration::from_millis(5)).await,
            Ok(None)
        );
    }
    job.finish(&worker.db, confirmed(false, None)).unwrap();
    drop(worker);
    let app = Client::open(&path).unwrap();
    let r = app.get_run(&receipt).unwrap();
    assert_eq!(r.wait().await.unwrap().output.answer, "answer");
    assert_eq!(r.status().unwrap().status, "done");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn lost_worker_never_replays_a_claim_and_does_not_touch_inline_work() {
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("db");
    let c = Client::open(&path).unwrap();
    let s = setup(&c).await;
    let msg = Message::new("once", "do not repeat");
    let run = s.enqueue(&msg).await.unwrap();
    let other = c
        .session(&SessionInput {
            agent_id: "a".into(),
            request_id: "other".into(),
        })
        .await
        .unwrap();
    let inline = admit(&c.db, other.id, &input(&other, "inline"))
        .unwrap()
        .1
        .unwrap();
    {
        let worker = RunWorker::open(&path, RuntimeConfig::default()).unwrap();
        let _lost = claim(&worker.db).unwrap().unwrap();
    }
    for _ in 0..2 {
        let worker = RunWorker::open(&path, RuntimeConfig::default()).unwrap();
        assert_eq!(
            run.status().unwrap().reason.as_deref(),
            Some("worker_restarted")
        );
        assert_eq!(s.enqueue(&msg).await.unwrap().result(), Err(Error::Unknown));
        assert!(!worker.run_once().await.unwrap());
    }
    assert_eq!(other.status("inline").unwrap().status, "pending");
    inline.finish(&c.db, confirmed(false, None)).unwrap();
    assert_eq!(
        s.events()
            .await
            .unwrap()
            .iter()
            .filter(|e| e.kind == EventKind::Unknown)
            .count(),
        1
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn batch_uses_free_slot_for_other_session_and_keeps_success_after_failure() {
    let c = Client::in_memory().unwrap();
    let s = setup(&c).await;
    let b = c
        .session(&SessionInput {
            request_id: "b".into(),
            agent_id: "a".into(),
        })
        .await
        .unwrap();
    let job = admit(&c.db, s.id, &input(&s, "first")).unwrap().1.unwrap();
    let batch = c
        .batch([
            (s.clone(), Message::new("first", "question")),
            (s.clone(), Message::new("later", "later")),
            (b.clone(), Message::new("fail", "no image")),
        ])
        .concurrency(2)
        .start()
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while b.status("fail").is_err() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(s.status("later").unwrap_err(), Error::NotFound);
    job.finish(&c.db, confirmed(false, None)).unwrap();
    let values = batch.wait().await.unwrap();
    assert_eq!(values[0].as_ref().unwrap().output.answer, "answer");
    assert!(matches!(values[1], Err(Error::Configuration(_))));
    assert!(matches!(values[2], Err(Error::Configuration(_))));
}
