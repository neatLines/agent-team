use managed_agents_sdk::sessions::*;
use std::{fs, path::PathBuf, time::Duration};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn session(c: &Client, key: &str) -> Session {
    c.register(&Agent { id: "test".into() }).await.unwrap();
    c.session(&SessionInput {
        agent_id: "test".into(),
        request_id: key.into(),
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn run_stream_is_filtered_resumable_and_finite() {
    let c = Client::in_memory().unwrap();
    let s = session(&c, "s").await;
    let _ = s.send(&Message::new("a", "previous")).await;
    let run = s.run(&Message::new("b", "test")).await.unwrap();
    assert!(matches!(run.wait().await, Err(Error::Configuration(_))));
    let mut events = run.events().unwrap();
    let event = events.recv().await.unwrap().unwrap();
    assert_eq!(event.kind, EventKind::Message);
    let mut resumed = c
        .get_run(&run.receipt())
        .unwrap()
        .events_after(Some(event.id))
        .unwrap();
    let mut last = None;
    while let Some(event) = resumed.recv().await {
        let event = event.unwrap();
        assert_eq!(event.request_id.as_deref(), Some("b"));
        last = Some(event);
    }
    let last = last.unwrap();
    assert_eq!(last.kind, EventKind::Failed);
    assert!(
        run.events_after(Some(last.id))
            .unwrap()
            .recv()
            .await
            .is_none()
    );
    assert_eq!(run.cancel().await, Err(Error::Conflict));
    assert_eq!(
        s.enqueue(&Message::new("z", "x")).await.unwrap_err(),
        Error::Unsupported
    );
}

#[tokio::test]
async fn queue_survives_owner_restart_deduplicates_and_can_cancel_offline() {
    let root = Temp::new();
    let path = root.0.join("db");
    let msg = Message::new("one", "work");
    let receipt = {
        let c = Client::open(&path).unwrap();
        let s = session(&c, "s").await;
        let run = s.enqueue(&msg).await.unwrap();
        assert_eq!(s.enqueue(&msg).await.unwrap().receipt(), run.receipt());
        assert_eq!(
            s.enqueue(&Message::new("one", "different"))
                .await
                .unwrap_err(),
            Error::Conflict
        );
        assert_eq!(s.close().await, Err(Error::Conflict));
        run.receipt()
    };
    let c = Client::open(&path).unwrap();
    let run = c.get_run(&receipt).unwrap();
    assert_eq!(run.status().unwrap().status, "queued");
    assert_eq!(run.wait_timeout(Duration::from_millis(2)).await, Ok(None));
    run.cancel().await.unwrap();
    assert_eq!(run.wait().await, Err(Error::Cancelled));
    let other = session(&c, "other").await.enqueue(&msg).await.unwrap();
    let worker = RunWorker::open(&path, RuntimeConfig::default()).unwrap();
    assert!(worker.run_once().await.unwrap());
    assert!(!worker.run_once().await.unwrap());
    assert!(matches!(other.result(), Err(Error::Configuration(_))));
    assert_eq!(run.result(), Err(Error::Cancelled));
}

#[tokio::test]
async fn batch_serializes_one_session_and_preserves_positions() {
    let c = Client::in_memory().unwrap();
    let a = session(&c, "a").await;
    let b = session(&c, "b").await;
    let results = c
        .batch([
            (a.clone(), Message::new("first", "a")),
            (b, Message::new("", "bad")),
            (a.clone(), Message::new("next", "b")),
            (a.clone(), Message::new("next", "changed")),
        ])
        .concurrency(3)
        .run()
        .await
        .unwrap();
    assert_eq!(results.len(), 4);
    assert!(matches!(results[0], Err(Error::Configuration(_))));
    assert_eq!(results[1], Err(Error::Invalid));
    assert!(matches!(results[2], Err(Error::Configuration(_))));
    assert_eq!(results[3], Err(Error::Conflict));
    assert!(c.batch([]).concurrency(0).start().is_err());
    let other = Client::in_memory().unwrap();
    assert!(
        other
            .batch([(a, Message::new("new", "bad"))])
            .start()
            .is_err()
    );
}

#[tokio::test]
async fn cancel_skips_queued_work_and_never_cancels_someone_elses_run() {
    let root = Temp::new();
    let c = Client::open(root.0.join("db")).unwrap();
    let a = session(&c, "a").await;
    let b = session(&c, "b").await;
    let m = Message::new("id", "text");
    let run = a.enqueue(&m).await.unwrap();
    let handle = c.batch([(a, m.clone()), (b.clone(), m)]).start().unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    handle.cancellation().cancel();
    assert_eq!(
        handle.wait().await.unwrap(),
        vec![Err(Error::Cancelled), Err(Error::Cancelled)]
    );
    assert_eq!(run.status().unwrap().status, "queued");
    assert_eq!(b.get_run("id").unwrap_err(), Error::NotFound);
}

#[tokio::test]
async fn artifacts_are_binary_safe_and_confined_to_the_work_mount() {
    let tmp = Temp::new();
    let dir = tmp.0.join("work");
    fs::create_dir_all(dir.join("sub")).unwrap();
    fs::write(tmp.0.join("value"), "private-token").unwrap();
    let data = "大文件".repeat(9000);
    fs::write(dir.join("long"), &data).unwrap();
    fs::write(dir.join("sub/bytes"), [0, 255, 1]).unwrap();
    fs::write(dir.join("secret"), "A private-token B").unwrap();
    fs::hard_link(tmp.0.join("value"), dir.join("hard")).unwrap();
    std::os::unix::fs::symlink(&tmp.0, dir.join("out")).unwrap();
    std::os::unix::fs::symlink("long", dir.join("link")).unwrap();
    let c = Client::in_memory().unwrap();
    let s = session(&c, "s").await;
    assert_eq!(s.artifacts().list().await, Err(Error::Unsupported));
    s.configure(&SessionConfig {
        workspace: WorkspaceSpec {
            cwd: "/work".into(),
            mounts: vec![
                Mount {
                    source: dir.display().to_string(),
                    target: "/work".into(),
                    readonly: false,
                },
                Mount {
                    source: tmp.0.display().to_string(),
                    target: "/run/secrets/TEST".into(),
                    readonly: true,
                },
            ],
        },
        ..Default::default()
    })
    .await
    .unwrap();
    let files = s.artifacts();
    assert_eq!(files.list().await.unwrap(), ["long", "secret"]);
    assert_eq!(files.list_dir("sub").await.unwrap(), ["bytes"]);
    for name in [
        "../value",
        "/etc/passwd",
        "sub/../long",
        "out/value",
        "link",
        "hard",
        "secret",
        ".",
        "",
    ] {
        assert!(files.read(name).await.is_err(), "{name}");
    }
    assert_eq!(files.preview("secret", 7).await, Err(Error::Forbidden));
    assert_eq!(files.read_text("long").await.unwrap(), data);
    assert_eq!(files.read_limited("long", 8).await, Err(Error::Invalid));
    assert_eq!(files.preview("long", 9).await.unwrap(), "大文件".as_bytes());
    let dest = tmp.0.join("result");
    files.download("sub/bytes", &dest).await.unwrap();
    assert_eq!(fs::read(&dest).unwrap(), [0, 255, 1]);
    assert_eq!(files.download("long", &dest).await, Err(Error::Conflict));
}

#[tokio::test]
async fn paused_queue_is_skipped_and_disabled_agents_never_start() {
    let tmp = Temp::new();
    let path = tmp.0.join("db");
    let c = Client::open(&path).unwrap();
    let worker = RunWorker::open(&path, Default::default()).unwrap();
    let s = session(&c, "s").await;
    let run = s.enqueue(&Message::new("q", "queued")).await.unwrap();
    run.pause().await.unwrap();
    assert_eq!(run.status().unwrap().status, "paused");
    assert_eq!(c.pending_runs().unwrap(), [run.receipt()]);
    assert!(!worker.run_once().await.unwrap());
    c.configure(
        "test",
        &Profile {
            disabled: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    run.resume().await.unwrap();
    assert_eq!(run.status().unwrap().status, "queued");
    assert!(worker.run_once().await.unwrap());
    assert_eq!(run.wait().await, Err(Error::Forbidden));
    assert!(c.pending_runs().unwrap().is_empty());
}
