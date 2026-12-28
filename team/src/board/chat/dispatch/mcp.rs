// Stateless Streamable HTTP. Only the currently running group turn can use its key.
use super::*;
use axum::{http::HeaderMap, response::IntoResponse};
use tokio::time::{Duration, Instant, timeout_at};

pub(crate) fn routes() -> Router<App> {
    Router::new().route("/mcp", post(handle))
}

fn tools() -> Value {
    let id = json!({"type":"integer","minimum":1});
    let message = json!({"type":"string","minLength":1,"maxLength":6000});
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}});
    json!({"tools":[
        tool("team_members","列出当前群成员、职责和负责人。",json!({}),&[]),
        tool("team_send","发送群消息。以 @姓名 和空格开头定向请求协作，返回 request_id，空闲自动唤醒。未点名仅展示在群时间线，其他员工不会收到。共享约定请写入 /shared。",json!({"message":message}),&["message"]),
        tool("team_reply","提前回复收到的请求。每个请求只回传一次，未提前回复时自动回传本轮最终答复。",json!({"request_id":id,"message":message}),&["request_id","message"]),
        tool("team_inbox","取走当前群最多 12 条未读同事消息，由当前任务处理。无需轮询，未读消息空闲后自动处理。",json!({}),&[]),
        tool("team_wait","仅在依赖结果时等待自己发出的请求，读取结果后不会重复唤醒。超时不取消请求。",json!({"request_id":id,"seconds":{"type":"integer","minimum":1,"maximum":300,"default":60}}),&["request_id"])
    ]})
}

#[derive(Deserialize)]
#[serde(
    tag = "name",
    content = "arguments",
    rename_all = "snake_case",
    deny_unknown_fields
)]
enum Tool {
    #[serde(rename = "team_members")]
    Members {},
    #[serde(rename = "team_send")]
    Send { message: String },
    #[serde(rename = "team_reply")]
    Reply { request_id: i64, message: String },
    #[serde(rename = "team_inbox")]
    Inbox {},
    #[serde(rename = "team_wait")]
    Wait {
        request_id: i64,
        seconds: Option<u64>,
    },
}

fn channel(app: &App, db: &Connection, key: &str) -> Result<Channel> {
    db.query_row(
        "SELECT t.room,t.target,d.turn,d.root FROM mcp_keys k JOIN dispatch d USING(turn)
        JOIN turns t ON t.id=d.turn WHERE k.token=? AND d.state='running'",
        [key],
        |r| {
            Ok(Channel {
                app: app.clone(),
                id: r.get(0)?,
                member: r.get(1)?,
                turn: r.get(2)?,
                root: r.get(3)?,
            })
        },
    )
    .optional()
    .map_err(|_| ERR)?
    .ok_or(StatusCode::FORBIDDEN)
}

fn execute(app: &App, key: &str, tool: &Tool) -> Result<String> {
    let db = app.db.lock().map_err(|_| ERR)?;
    let c = channel(app, &db, key)?;
    match tool {
        Tool::Members {} => {
            let r = room(&db, c.id)?;
            let mut members = Vec::new();
            for (id, role) in &r.space.roles {
                let e = employee(&db, id)?;
                members.push(
                    json!({"name":e.name,"self":id==&c.member,"lead":id==&r.space.lead,
                    "role":if role.trim().is_empty(){&e.title}else{role}}),
                );
            }
            Ok(json!(members).to_string())
        }
        Tool::Send { message } => {
            let (id, to) = c.post(&db, message)?;
            if let Some(to) = to {
                wake(app, c.id, &to);
                Ok(json!({"request_id":id,"queued":true}).to_string())
            } else {
                Ok("已在群时间线展示，未投递给员工".into())
            }
        }
        Tool::Reply {
            request_id,
            message,
        } => {
            let (_, to) = c.reply(&db, *request_id, message)?;
            app.changed.notify_waiters();
            wake(app, c.id, &to);
            Ok(format!("已回复 #{request_id}"))
        }
        Tool::Inbox {} => c.receive(&db, None),
        Tool::Wait { request_id, .. } => c.receive(&db, Some(*request_id)),
    }
}

async fn invoke(app: &App, key: &str, tool: Tool) -> Result<String> {
    let seconds = match tool {
        Tool::Wait { seconds, .. } => seconds.unwrap_or(60),
        _ => return execute(app, key, &tool),
    };
    if !(1..=300).contains(&seconds) {
        return Err(BAD);
    }
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let changed = app.changed.notified();
        let value = execute(app, key, &tool)?;
        if value != "pending" {
            return Ok(value);
        }
        if timeout_at(deadline, changed).await.is_err() {
            return Ok("等待超时，请求仍有效，可稍后再查".into());
        }
    }
}
pub(super) async fn handle(
    State(app): State<App>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Result<Response> {
    if headers.contains_key("origin") {
        return Err(StatusCode::FORBIDDEN);
    }
    let key = headers
        .get("x-team-key")
        .and_then(|h| h.to_str().ok())
        .ok_or(StatusCode::FORBIDDEN)?;
    {
        let db = app.db.lock().map_err(|_| ERR)?;
        channel(&app, &db, key)?;
    }
    let id = &body["id"];
    let error = |code: i32, message: &str| {
        Json(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
            .into_response()
    };
    let method = body["method"].as_str().unwrap_or_default();
    if body["jsonrpc"] != "2.0" || method.is_empty() {
        return Ok(error(-32600, "Invalid request"));
    }
    if body.get("id").is_none() {
        return Ok(StatusCode::ACCEPTED.into_response());
    }
    let mut params = body["params"].clone();
    let result = match method {
        "initialize" => {
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| matches!(*v, "2025-03-26" | "2025-06-18" | "2025-11-25"))
                .unwrap_or("2025-11-25");
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"team","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => tools(),
        "tools/call" => {
            if !params.is_object() {
                return Ok(error(-32602, "Invalid params"));
            }
            if params["arguments"].is_null() {
                params["arguments"] = json!({})
            }
            let Ok(tool) = serde_json::from_value(
                json!({"name":params["name"],"arguments":params["arguments"]}),
            ) else {
                return Ok(error(-32602, "Invalid tool or arguments"));
            };
            let (text, failed) = match invoke(&app, key, tool).await {
                Ok(s) => {
                    let failed = s.starts_with("failed ");
                    (s, failed)
                }
                Err(CONFLICT) => ("已回复或协作额度已用完".into(), true),
                Err(_) => ("请核对本群成员、请求编号及参数".into(), true),
            };
            json!({"content":[{"type":"text","text":text}],"isError":failed})
        }
        _ => return Ok(error(-32601, "Method not found")),
    };
    Ok(Json(json!({"jsonrpc":"2.0","id":id,"result":result})).into_response())
}
