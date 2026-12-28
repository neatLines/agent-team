use super::*;
use std::{
    io::{BufRead, BufReader, Read},
    net::TcpListener,
    thread,
};

const KEY: &str = "12345678123456781234567812345678";
fn runtime() -> RuntimeConfig {
    RuntimeConfig {
        bindings: std::env::temp_dir().join(uuid::Uuid::new_v4().to_string()),
        images: [("codex".to_string(), "image".to_string())].into(),
        ..Default::default()
    }
}

// A loopback ADX peer controls the point at which the connection disappears.
fn peer(f: impl FnOnce(TcpListener) + Send + 'static) -> (Adx, thread::JoinHandle<()>) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let adx = Adx {
        client: reqwest::blocking::Client::builder()
            .no_proxy()
            .build()
            .unwrap(),
        origin: format!("http://{}", server.local_addr().unwrap()),
        token: "fixture".into(),
    };
    let task = thread::spawn(move || f(server));
    (adx, task)
}
fn request(
    server: &TcpListener,
    method: &str,
    respond: impl FnOnce(&str, &Value) -> Option<(u16, Value)>,
) {
    let mut reader = BufReader::new(server.accept().unwrap().0);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert!(line.starts_with(method), "{line}");
    let mut id = String::new();
    let mut size = 0;
    loop {
        line.clear();
        assert!(reader.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("X-Request-Id") {
                id = v.trim().to_owned()
            }
            if k.eq_ignore_ascii_case("Content-Length") {
                size = v.trim().parse().unwrap()
            }
        }
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).unwrap();
    let body = if size == 0 {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    if let Some((status, payload)) = respond(&id, &body) {
        let body = payload.to_string();
        write!(
            reader.get_mut(),
            "HTTP/1.1 {status} test\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    }
}
#[test]
fn create_loss_and_restart_reuse_the_committed_identity() {
    let rt = runtime();
    let file = path(&rt.bindings, KEY).unwrap();
    let log = file.clone();
    let (adx, task) = peer(move |server| {
        let mut original = None;
        request(&server, "POST /api/environment", |id, body| {
            let data = fs::read_to_string(log).unwrap();
            assert!(!data.contains("hello"));
            assert!(data.contains(id) && data.contains(body["name"].as_str().unwrap()));
            original = Some((id.to_owned(), body.clone()));
            None
        });
        request(&server, "GET /api/instances", |_, _| Some((503, json!({}))));
        request(&server, "GET /api/instances", |_, _| Some((404, json!({}))));
        request(&server, "POST /api/environment", |id, body| {
            assert_eq!(Some((id.to_owned(), body.clone())), original);
            Some((
                200,
                json!({"environmentId":format!("default-{}",body["name"].as_str().unwrap()),"requestId":id,"status":"running","creationGeneration":5}),
            ))
        });
    });
    // A new worker reconstructs its first-turn workspace before looking up the lease.
    let attempt = || {
        let mut workspace = WorkspaceSpec::default();
        let native = super::super::native::Native::prepare(
            &rt,
            KEY,
            &mut workspace,
            None,
            &Profile::default(),
            &SessionConfig::default(),
            "hello",
        )
        .unwrap();
        Lease::acquire(&rt, &adx, KEY, "codex", workspace, native.fresh_home)
    };
    assert!(attempt().is_err());
    assert!(file.exists());
    let (lease, _) = attempt().unwrap();
    assert_eq!(lease.env.generation, 5);
    task.join().unwrap();
    fs::remove_dir_all(rt.bindings).unwrap();
}
#[test]
fn successful_create_with_wrong_identity_cannot_be_adopted() {
    let rt = runtime();
    let (adx, task) = peer(move |server| {
        request(&server, "POST /api/environment", |_, _| {
            Some((
                200,
                json!({"status":"running","environmentId":"different","requestId":"wrong"}),
            ))
        });
    });
    assert!(Lease::acquire(&rt, &adx, KEY, "codex", WorkspaceSpec::default(), None).is_err());
    task.join().unwrap();
    fs::remove_dir_all(rt.bindings).unwrap();
}

#[test]
fn lost_create_reply_reconciles_and_delete_failure_stays_releasing() {
    let rt = runtime();
    let file = path(&rt.bindings, KEY).unwrap();
    let (adx, task) = peer(|server| {
        let mut target = String::new();
        request(&server, "POST /api/environment", |_, body| {
            target = format!("default-{}", body["name"].as_str().unwrap());
            None
        });
        let observed = |_: &str, _: &Value| {
            Some((
                200,
                json!([{"id":target,"image":"image","creation_generation":11,"status":"running"}]),
            ))
        };
        request(&server, "GET /api/instances", observed);
        request(&server, "GET /api/instances", observed);
        request(&server, "DELETE /api/environment", |_, _| {
            Some((503, json!({})))
        });
        request(&server, "GET /api/instances", |_, _| Some((404, json!({}))));
    });
    let (lease, _) =
        Lease::acquire(&rt, &adx, KEY, "codex", WorkspaceSpec::default(), None).unwrap();
    assert_eq!(lease.env.generation, 11);
    assert!(lease.retire(&rt.bindings, KEY, &adx).is_err());
    let old: Lease = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert!(matches!(old.state, Phase::Releasing));
    old.retire(&rt.bindings, KEY, &adx).unwrap();
    assert!(!file.exists());
    task.join().unwrap();
    fs::remove_dir_all(rt.bindings).unwrap();
}

#[test]
fn changed_generation_blocks_release_of_a_replacement() {
    let rt = runtime();
    let (adx, task) = peer(|server| {
        let mut target = String::new();
        request(&server, "POST /api/environment", |id, body| {
            target = format!("default-{}", body["name"].as_str().unwrap());
            Some((
                200,
                json!({"environmentId":target,"requestId":id,"status":"running","creationGeneration":1}),
            ))
        });
        request(&server, "GET /api/instances", |_, _| {
            Some((
                200,
                json!([{"id":target,"status":"running","creation_generation":2}]),
            ))
        });
    });
    let (lease, _) =
        Lease::acquire(&rt, &adx, KEY, "codex", WorkspaceSpec::default(), None).unwrap();
    assert!(lease.retire(&rt.bindings, KEY, &adx).is_err());
    assert!(path(&rt.bindings, KEY).unwrap().exists());
    task.join().unwrap();
    fs::remove_dir_all(rt.bindings).unwrap();
}

#[test]
fn only_confirmed_pre_assignment_failure_discards_intent() {
    let rt = runtime();
    let file = path(&rt.bindings, KEY).unwrap();
    let (adx, task) = peer(move |server| {
        request(&server, "POST /api/environment", |_, _| {
            Some((400, json!({})))
        });
        request(&server, "GET /api/instances", |_, _| Some((404, json!({}))));
        request(&server, "GET /api/instances", |_, _| Some((404, json!({}))));
        request(&server, "POST /api/environment", |id, spec| {
            Some((
                409,
                json!({
                    "error":{"requestId":id,"environmentId":crate::environment_id(spec).unwrap(),
                        "outcome":"not_started","retry":"never"}
                }),
            ))
        });
    });
    let attempt = || Lease::acquire(&rt, &adx, KEY, "codex", WorkspaceSpec::default(), None);
    assert!(attempt().is_err());
    assert!(file.exists());
    assert!(attempt().is_err());
    assert!(!file.exists());
    task.join().unwrap();
    fs::remove_dir_all(rt.bindings).unwrap();
}
