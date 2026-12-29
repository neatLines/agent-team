mod catalog;
mod engine;
mod grade;
#[cfg(test)]
mod tests;

use axum::{
    Json, Router,
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{Html, Response},
    routing::{get, post},
};
use catalog::{AgentSpec, Catalog};
use managed_agents_sdk::{
    PermissionPolicy,
    sessions::{self, Client, RuntimeConfig},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    env, fs,
    net::Ipv4Addr,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

struct App {
    db: Mutex<Catalog>,
    client: Client,
    root: PathBuf,
    configs: BTreeMap<String, String>,
}
type Shared = Arc<App>;
type Api = Result<Json<Value>, (StatusCode, String)>;
fn bad(s: String) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, s)
}

fn persist(root: &Path, c: &Catalog) -> Result<(), String> {
    let next = root.join("catalog.tmp");
    let write = || -> managed_agents_sdk::Result<()> {
        let f = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&next)?;
        serde_json::to_writer(&f, c)?;
        f.sync_all()?;
        fs::rename(next, root.join("catalog.json"))?;
        Ok(())
    };
    write().map_err(|_| "无法保存测评记录".into())
}
impl App {
    fn change<T>(
        &self,
        update: impl FnOnce(&mut Catalog) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut locked = self.db.lock().map_err(|_| "测评库不可用")?;
        let mut data = locked.clone();
        let value = update(&mut data)?;
        persist(&self.root, &data)?;
        *locked = data;
        Ok(value)
    }
    fn read(&self) -> Result<Catalog, String> {
        self.db
            .lock()
            .map(|v| v.clone())
            .map_err(|_| "测评库不可用".into())
    }
    fn stopping(&self) -> bool {
        self.db
            .lock()
            .map_or(true, |c| c.job.as_ref().is_none_or(|j| j.cancel))
    }
}

async fn state(State(app): State<Shared>) -> Api {
    let mut body = json!(app.read().map_err(bad)?);
    body["adapters"] = json!(
        app.configs
            .keys()
            .map(|id| (id, sessions::reasoning_efforts(id)))
            .collect::<BTreeMap<_, _>>()
    );
    Ok(Json(body))
}
async fn agent(State(app): State<Shared>, Json(spec): Json<AgentSpec>) -> Api {
    spec.validate().map_err(bad)?;
    if !app.configs.contains_key(&spec.adapter) {
        return Err(bad("未配置执行器".into()));
    }
    let id = app
        .change(|c| {
            c.agents.push(spec);
            Ok(c.agents.len() - 1)
        })
        .map_err(bad)?;
    Ok(Json(json!(id)))
}
async fn suite(State(app): State<Shared>, Json(suite): Json<grade::Suite>) -> Api {
    suite.validate().map_err(bad)?;
    let id = app
        .change(|c| {
            c.suites.push(suite);
            Ok(c.suites.len() - 1)
        })
        .map_err(bad)?;
    Ok(Json(json!(id)))
}
#[derive(Deserialize)]
struct Start {
    suite: usize,
    agents: Vec<usize>,
}
async fn start(State(app): State<Shared>, Json(start): Json<Start>) -> Api {
    let id = app
        .change(|c| c.start(start.suite, start.agents))
        .map_err(bad)?;
    engine::launch(app, id, None);
    Ok(Json(json!(id)))
}
#[derive(Deserialize)]
struct Improve {
    run: usize,
    agent: usize,
}
async fn improve(State(app): State<Shared>, Json(q): Json<Improve>) -> Api {
    let prompt = app.change(|c| c.improve(q.run, q.agent)).map_err(bad)?;
    engine::launch(app, q.run, Some(prompt));
    Ok(Json(json!(q.run)))
}
#[derive(Deserialize)]
struct Select {
    run: usize,
}
async fn promote(State(app): State<Shared>, Json(q): Json<Select>) -> Api {
    app.change(|c| c.promote(q.run)).map_err(bad)?;
    Ok(Json(json!(true)))
}
async fn stop(State(app): State<Shared>, Json(q): Json<Select>) -> Api {
    app.change(|c| {
        let job = c
            .job
            .as_mut()
            .filter(|j| j.run == q.run)
            .ok_or("任务已结束")?;
        job.cancel = true;
        Ok(())
    })
    .map_err(bad)?;
    Ok(Json(json!(true)))
}

async fn guard(
    State(hosts): State<Vec<String>>,
    req: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let h = req.headers();
    let host = h
        .get("host")
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::FORBIDDEN)?;
    if !hosts.iter().any(|name| name.eq_ignore_ascii_case(host))
        || h.get("origin")
            .is_some_and(|v| v.to_str().ok() != Some(format!("http://{host}").as_str()))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut res = next.run(req).await;
    res.headers_mut().insert(
        "cache-control",
        axum::http::HeaderValue::from_static("no-store"),
    );
    res.headers_mut().insert(
        "x-frame-options",
        axum::http::HeaderValue::from_static("DENY"),
    );
    Ok(res)
}

fn router(app: Shared, hosts: Vec<String>) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../web/index.html")) }),
        )
        .route(
            "/eval.css",
            get(|| async {
                (
                    [("content-type", "text/css; charset=utf-8")],
                    include_str!("../web/eval.css"),
                )
            }),
        )
        .route(
            "/eval.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../web/eval.js"),
                )
            }),
        )
        .route("/api/state", get(state))
        .route("/api/agents", post(agent))
        .route("/api/suites", post(suite))
        .route("/api/runs", post(start))
        .route("/api/improve", post(improve))
        .route("/api/stop", post(stop))
        .route("/api/promote", post(promote))
        .with_state(app)
        .layer(middleware::from_fn_with_state(hosts, guard))
}

#[tokio::main]
async fn main() -> managed_agents_sdk::Result<()> {
    let root = PathBuf::from(env::var("EVAL_STATE_DIR")?);
    if !root.is_absolute() {
        return Err("EVAL_STATE_DIR must be an absolute path".into());
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(root.join("work"))?;
    let root = root.canonicalize()?;
    let mut configs = BTreeMap::new();
    let bindings = root.join("eval-bindings");
    let mut runtime = RuntimeConfig {
        bindings: bindings.clone(),
        timeout_seconds: Some(240),
        permission: PermissionPolicy::TrustedSandbox,
        proxy: env::var("MANAGED_AGENTS_PROXY").ok(),
        ..Default::default()
    };
    for id in sessions::adapters() {
        let key = format!("EVAL_{}", id.to_ascii_uppercase());
        if let Ok(image) = env::var(format!("{key}_IMAGE")) {
            let config = env::var(format!("{key}_CONFIG"))?;
            if !Path::new(&config).is_absolute() {
                return Err(format!("{key}_CONFIG must be an absolute path").into());
            }
            configs.insert(id.to_owned(), config);
            runtime.images.insert(id.to_owned(), image);
        }
    }
    let first = configs
        .keys()
        .next()
        .ok_or("provide EVAL_<ADAPTER>_IMAGE and EVAL_<ADAPTER>_CONFIG")?;
    let client = Client::open_with_config(root.join("eval-sessions.db"), runtime)?;
    let path = root.join("catalog.json");
    let mut catalog = if path.try_exists()? {
        serde_json::from_slice(&fs::read(path)?)?
    } else {
        Catalog::new(first)?
    };
    catalog.recover();
    persist(&root, &catalog)?;
    // Bindings belong only to this application's SDK database. Never replay interrupted work.
    if tokio::task::spawn_blocking(move || sessions::release_all(&bindings))
        .await?
        .is_err()
    {
        eprintln!("Some previous evaluation environments could not be released");
    }
    let app = Arc::new(App {
        db: Mutex::new(catalog),
        client,
        root,
        configs,
    });
    let port: std::num::NonZeroU16 = env::var("EVAL_PORT")
        .unwrap_or_else(|_| "8790".into())
        .parse()?;
    let local = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port.get())).await?;
    println!("Agent Eval http://127.0.0.1:{port}");
    let local = axum::serve(
        local,
        router(
            app.clone(),
            vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        ),
    );
    if let Ok(addr) = env::var("EVAL_TAILSCALE_IP") {
        let ip: Ipv4Addr = addr.parse()?;
        if !matches!(ip.octets(), [100, 64..=127, _, _]) {
            return Err("EVAL_TAILSCALE_IP must be a Tailscale IPv4 address".into());
        }
        let mut hosts = vec![format!("{ip}:{port}")];
        if let Ok(dns) = env::var("EVAL_TAILSCALE_DNS") {
            let dns = dns.trim_end_matches('.');
            if !dns.is_empty() {
                hosts.push(format!("{dns}:{port}"))
            }
        }
        let remote = tokio::net::TcpListener::bind((ip, port.get())).await?;
        println!("Agent Eval http://{ip}:{port}");
        tokio::try_join!(async { local.await }, async {
            axum::serve(remote, router(app, hosts)).await
        })?;
    } else {
        local.await?
    }
    Ok(())
}
