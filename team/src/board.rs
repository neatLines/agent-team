mod activity;
mod bindings;
mod guides;
mod resources;
use bindings::Grant;
mod chat;
mod projects;
use axum::{
    Json, Router,
    extract::{Path, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{Html, Response},
    routing::{get, post},
};
use managed_agents_sdk::sessions::{
    Agent, Client, Error as SdkError, Message, MessageResult, SessionConfig, SessionInput,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};

const BAD: StatusCode = StatusCode::BAD_REQUEST;
const ERR: StatusCode = StatusCode::INTERNAL_SERVER_ERROR;
const CONFLICT: StatusCode = StatusCode::CONFLICT;
type Result<T> = std::result::Result<T, StatusCode>;

#[derive(Clone, Default, PartialEq, Serialize)]
struct Conversation {
    settings: SessionConfig,
}

#[derive(Clone)]
struct App {
    db: Arc<Mutex<Connection>>,
    mcp_addr: std::net::SocketAddrV4,
    changed: Arc<tokio::sync::Notify>,
    client: Arc<Client>,
}
#[derive(Debug)]
enum DeliveryFailure {
    Setup,
    Execution(SdkError),
}
impl From<StatusCode> for DeliveryFailure {
    fn from(_: StatusCode) -> Self {
        Self::Setup
    }
}
impl From<SdkError> for DeliveryFailure {
    fn from(err: SdkError) -> Self {
        Self::Execution(err)
    }
}
impl DeliveryFailure {
    fn state(&self) -> &'static str {
        match self {
            Self::Execution(SdkError::Cancelled) => "cancelled",
            Self::Execution(SdkError::TimedOut) => "timed_out",
            Self::Execution(SdkError::ModelTransport) => "model_transport",
            Self::Execution(SdkError::Unknown) => "unknown",
            Self::Execution(SdkError::RecoveryRequired) => "recovery_required",
            _ => "failed",
        }
    }
}

impl App {
    async fn invoke(
        &self,
        member: &str,
        session_key: String,
        turn: i64,
        message: String,
        mut context: Conversation,
    ) -> std::result::Result<MessageResult, DeliveryFailure> {
        let id = format!("team-{member}");
        let p = {
            let db = self.db.lock().map_err(|_| ERR)?;
            chat::definition(&db, member)?
        };
        if p.disabled {
            return Err(CONFLICT.into());
        }
        self.client.register(&Agent { id: id.clone() }).await?;
        self.client.configure(&id, &p).await?;
        let session = self
            .client
            .session(&SessionInput {
                agent_id: id,
                request_id: session_key,
            })
            .await?;
        bindings::session(&mut context, session.id)?;
        let listener = chat::dispatch::attach(self, turn, member, session.id, &mut context)?;
        // Team explicitly applies employee edits between inputs. A change of adapter
        // with native history requires the user to choose a new context first.
        session.refresh_profile().await?;
        session.configure(&context.settings).await?;
        let input = Message::new(format!("turn/{turn}"), message);
        Ok(session.send_interactive(&input, listener).await?)
    }
}
async fn list(State(app): State<App>) -> Result<Json<Value>> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let mut state = chat::snapshot(&db)?;
    resources::snapshot(&db, &mut state)?;
    drop(db);
    if let Some(rooms) = state["rooms"].as_array_mut() {
        for r in rooms
            .iter_mut()
            .filter(|r| r["dm"] == false && r["archived"] != true)
        {
            let id = r["id"].to_string();
            r["checklist"] = json!(guides::checklist(&id).ok());
        }
    }
    Ok(Json(state))
}
fn tailnet_endpoint(status: &str, port: u16) -> std::io::Result<(Ipv4Addr, Vec<String>)> {
    let info: Value = serde_json::from_str(status)?;
    if info["BackendState"] != "Running" {
        return Err(std::io::Error::other("Tailscale is not running"));
    }
    let node = &info["Self"];
    let ip = node["TailscaleIPs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str()?.parse::<Ipv4Addr>().ok())
        .find(|ip| matches!(ip.octets(), [100, 64..=127, _, _]))
        .ok_or_else(|| std::io::Error::other("No Tailscale IPv4 address"))?;
    tailnet_hosts(ip, node["DNSName"].as_str().unwrap_or_default(), port)
}

fn tailnet_hosts(ip: Ipv4Addr, dns: &str, port: u16) -> std::io::Result<(Ipv4Addr, Vec<String>)> {
    if !matches!(ip.octets(), [100, 64..=127, _, _]) {
        return Err(std::io::Error::other("Invalid Tailscale IPv4 address"));
    }
    let mut hosts = vec![format!("{ip}:{port}")];
    let name = dns.strip_suffix('.').unwrap_or(dns);
    if !name.is_empty() {
        if name.split('.').any(|label| {
            label.is_empty()
                || !label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        }) {
            return Err(std::io::Error::other("Invalid Tailscale DNS name"));
        }
        hosts.push(format!("{name}:{port}"));
        if let Some((short, _)) = name.split_once('.') {
            hosts.push(format!("{short}:{port}"));
        }
    }
    Ok((ip, hosts))
}

fn allowed(hosts: &[String], host: &str, origin: Option<&str>) -> bool {
    hosts.iter().any(|name| name.eq_ignore_ascii_case(host))
        && origin.is_none_or(|s| {
            s.strip_prefix("http://")
                .is_some_and(|name| name.eq_ignore_ascii_case(host))
        })
}

async fn check_host(
    State(hosts): State<Vec<String>>,
    req: Request,
    next: Next,
) -> Result<Response> {
    let h = req.headers();
    let host = h
        .get("host")
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::FORBIDDEN)?;
    let origin = h
        .get("origin")
        .map(|v| v.to_str())
        .transpose()
        .map_err(|_| StatusCode::FORBIDDEN)?;
    if !allowed(&hosts, host, origin) {
        return Err(StatusCode::FORBIDDEN);
    }
    let mut response = next.run(req).await;
    response.headers_mut().insert(
        "cache-control",
        axum::http::HeaderValue::from_static("no-store"),
    );
    response.headers_mut().insert(
        "x-frame-options",
        axum::http::HeaderValue::from_static("DENY"),
    );
    Ok(response)
}
pub async fn serve(tailscale: bool) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let port = std::env::var("TEAM_WEB_PORT")
        .unwrap_or_else(|_| "8787".into())
        .parse::<std::num::NonZeroU16>()?
        .get();
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await?;
    let remote = if tailscale {
        let (ip, hosts) = if let Ok(ip) = std::env::var("TEAM_TAILSCALE_IP") {
            tailnet_hosts(
                ip.parse()?,
                &std::env::var("TEAM_TAILSCALE_DNS").unwrap_or_default(),
                port,
            )?
        } else {
            let output = std::process::Command::new("tailscale")
                .args(["status", "--json"])
                .output()?;
            if !output.status.success() {
                return Err("tailscale status failed".into());
            }
            tailnet_endpoint(std::str::from_utf8(&output.stdout)?, port)?
        };
        let socket = tokio::net::TcpListener::bind((ip, port)).await?;
        println!("Team http://{ip}:{port}");
        Some((socket, hosts))
    } else {
        None
    };
    let state = crate::state_dir();
    let client = Arc::new(Client::open_with_config(
        state.join("sessions.db"),
        crate::runtime(&state)?,
    )?);
    let mut conn = Connection::open(state.join("team.db"))?;
    resources::init(&conn).map_err(|_| "Resource initialization failed")?;
    resources::seed(&mut conn).map_err(|_| "Cannot register native config directories")?;
    chat::init(&conn).map_err(|_| "Cannot initialize chat storage")?;
    if chat::timeline::missing(&conn)? {
        chat::timeline::restore(&mut conn, client.activity(100).await?)?;
    }
    let mcp_addr = std::env::var("TEAM_MCP_ADDR")
        .unwrap_or_else(|_| "127.0.0.1:8788".into())
        .parse::<std::net::SocketAddrV4>()?;
    if mcp_addr.ip().is_unspecified() || mcp_addr.port() == 0 {
        return Err("TEAM_MCP_ADDR requires a specific IPv4 address and port".into());
    }
    let mcp_socket = tokio::net::TcpListener::bind(mcp_addr).await?;
    let app = App {
        changed: Default::default(),
        mcp_addr,
        db: Arc::new(Mutex::new(conn)),
        client,
    };
    chat::dispatch::recover(&app).map_err(|_| "chat recovery failed")?;
    chat::automation::start(app.clone());
    let mcp = axum::serve(
        mcp_socket,
        chat::dispatch::mcp::routes().with_state(app.clone()),
    );
    let router = Router::new()
        .merge(projects::routes())
        .route("/api/resources", post(resources::create))
        .route(
            "/api/resources/{id}",
            axum::routing::delete(resources::remove),
        )
        .merge(chat::automation::routes())
        .route("/api/activity", get(activity::stream))
        .route("/api/sessions/{id}/interrupt", post(activity::interrupt))
        .route(
            "/",
            get(|| async { Html(include_str!("../web/index.html")) }),
        )
        .route(
            "/team.css",
            get(|| async {
                (
                    [("content-type", "text/css; charset=utf-8")],
                    include_str!("../web/team.css"),
                )
            }),
        )
        .route(
            "/markdown-it.min.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../web/vendor/markdown-it.min.js"),
                )
            }),
        )
        .route(
            "/team.js",
            get(|| async {
                (
                    [("content-type", "text/javascript; charset=utf-8")],
                    include_str!("../web/team.js"),
                )
            }),
        )
        .route("/api/board", get(list))
        .route("/api/guides/{kind}/{id}", get(chat::guide))
        .route("/api/staff", post(chat::add_employee))
        .route("/api/staff/{id}", post(chat::edit_employee))
        .route("/api/rooms", post(chat::group))
        .route(
            "/api/rooms/{id}/messages",
            get(chat::messages).post(chat::send),
        )
        .route("/api/rooms/{id}/attachments", chat::uploads::route())
        .route("/api/sessions/{id}/reset", post(activity::reset))
        .route("/api/sessions/{id}/pause", post(activity::pause))
        .route("/api/sessions/{id}/resume", post(activity::resume))
        .route(
            "/api/memory/{kind}/{id}",
            get(chat::memory).post(chat::save_memory),
        )
        .with_state(app);
    println!("Team http://127.0.0.1:{port}");
    let protected = |hosts: Vec<String>| {
        router
            .clone()
            .layer(middleware::from_fn_with_state(hosts, check_host))
    };
    let local = axum::serve(
        listener,
        protected(vec![
            format!("127.0.0.1:{port}"),
            format!("localhost:{port}"),
        ]),
    );
    if let Some((socket, hosts)) = remote {
        tokio::select! {
            result=mcp=>result?,
            result=local=>result?,
            result=axum::serve(socket,protected(hosts))=>result?,
        }
    } else {
        tokio::select! {result=mcp=>result?,result=local=>result?}
    }
    Ok(())
}

#[cfg(test)]
mod listener_tests {
    use super::*;
    #[test]
    fn model_disconnect_is_distinct_from_losing_the_execution_receipt() {
        assert_eq!(
            DeliveryFailure::from(SdkError::ModelTransport).state(),
            "model_transport"
        );
        assert_eq!(DeliveryFailure::from(SdkError::Unknown).state(), "unknown");
    }

    #[test]
    fn docker_listener_restricts_hosts_to_selected_port() {
        let (_, hosts) =
            tailnet_hosts("100.64.0.1".parse().unwrap(), "team.example.ts.net.", 19787).unwrap();
        assert!(allowed(&hosts, "team:19787", None));
        assert!(!allowed(&hosts, "team:8787", None));
        assert!(tailnet_hosts(Ipv4Addr::UNSPECIFIED, "", 19787).is_err());
        assert!(tailnet_hosts("100.64.0.1".parse().unwrap(), "bad/name", 19787).is_err());
    }
    #[test]
    fn tailnet_hosts_and_origins() {
        let (ip,hosts)=tailnet_endpoint(r#"{"BackendState":"Running","Self":{"DNSName":"example.test.ts.net.","TailscaleIPs":["fd00::1","100.77.88.99"]}}"#,8787).unwrap();
        assert_eq!(ip.to_string(), "100.77.88.99");
        for host in [
            "100.77.88.99:8787",
            "example:8787",
            "example.test.ts.net:8787",
        ] {
            assert!(allowed(&hosts, host, Some(&format!("http://{host}"))));
            assert!(allowed(&hosts, host, None));
            assert!(!allowed(&hosts, host, Some("http://other:8787")));
        }
        assert!(!allowed(&hosts, "other:8787", None));
        assert!(
            tailnet_endpoint(
                r#"{"BackendState":"Stopped","Self":{"TailscaleIPs":["100.77.88.99"]}}"#,
                8787
            )
            .is_err()
        );
        assert!(
            tailnet_endpoint(
                r#"{"BackendState":"Running","Self":{"TailscaleIPs":["0.0.0.0"]}}"#,
                8787
            )
            .is_err()
        );
    }
}
