use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Run,
    Pause,
    Stop,
}
/// Delivery feedback is distinct from assistant text. A missing receipt
/// after a transport failure is ambiguous and must not trigger blind replay.
pub enum Interaction {
    Poll { can_steer: bool },
    Accepted,
    Deferred,
    Report(String),
}
pub type Listener = Box<dyn FnMut(Interaction) -> Option<String> + Send>;
/// Applies to ACP permission requests. Native CLI policies still apply.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionPolicy {
    #[default]
    Decline,
    /// Approve only ACP allow_once choices without changing CLI startup mode.
    AllowOnce,
    /// Also activate full-access modes for the bundled Codex and DSH binaries.
    TrustedSandbox,
}
/// Protocol declarations at the start of this input. No claims about future calls.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Negotiated {
    pub resume: bool,
    pub steering: bool,
    pub http_mcp: Option<bool>,
    pub reasoning_effort: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StopReason {
    #[default]
    EndTurn,
    Cancelled,
    MaxTokens,
    MaxTurnRequests,
    Refusal,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    Pending,
    InProgress,
    Completed,
    Failed,
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolEvent {
    pub kind: String,
    pub call_id: Option<String>,
    pub status: Option<ToolStatus>,
    pub update: bool,
}
pub enum Progress {
    Capabilities(Negotiated),
    Ready(String),
    Sent,
    Report(String),
    Poll(bool),
    Receipt(bool),
    Text(String),
    Tool(ToolEvent),
    Paused,
    Resumed,
}
#[derive(Default)]
pub struct Reply {
    pub stop_reason: StopReason,
    pub session: String,
    pub answer: String,
    last_message: Option<String>,
    after_tool: bool,
    transport_ended: bool,
    pub model: String,
    pub usage: Usage,
    adapter: Option<&'static adapters::Adapter>,
    tools: std::collections::HashMap<String, String>,
}
/// Streamable HTTP server supplied by the caller for ACP setup and resume.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct McpServer {
    pub name: String,
    pub url: String,
    pub headers: std::collections::BTreeMap<String, String>,
}
impl std::fmt::Debug for McpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServer")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}
impl McpServer {
    fn acp(&self) -> Value {
        let headers: Vec<_> = self
            .headers
            .iter()
            .map(|(name, value)| json!({"name":name,"value":value}))
            .collect();
        json!({"type":"http","name":self.name,"url":self.url,"headers":headers})
    }
}
pub struct Cli<'a> {
    pub permission: PermissionPolicy,
    pub mcp_servers: &'a [McpServer],
    pub adapter: &'a str,
    pub model: &'a str,
    pub reasoning_effort: &'a str,
    pub home: &'a str,
    pub session: Option<&'a str>,
    pub cwd: &'a str,
    pub envs: Value,
    pub credentials: Vec<&'a str>,
    /// Execd process deadline in seconds. None omits the deadline.
    pub timeout: Option<u64>,
}
pub fn exports(keys: &[&str]) -> Result<String> {
    let mut s = String::new();
    for k in keys {
        if k.is_empty()
            || k.starts_with(|c: char| c.is_ascii_digit())
            || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return Err("invalid credential name".into());
        }
        s.push_str(&format!(
            "{k}=$(cat /run/secrets/{k}/value) || exit 1; export {k}; "
        ));
    }
    Ok(s)
}

impl Cli<'_> {
    fn start_args(&self, id: &str, command: &str) -> Value {
        let mut args = json!({"command_id":id,"command":command,"envs":self.envs,"cwd":self.cwd,"want_stdin":true});
        if let Some(seconds) = self.timeout {
            args["timeout"] = json!(seconds);
        }
        args
    }
}
pub(crate) mod adapters;

// ACP stdio is newline-delimited JSON-RPC. A server can issue its own
// requests while a client request is outstanding, including with the same id.
struct Connection<'a> {
    adx: &'a Adx,
    env: &'a Environment,
    id: String,
    pid: u64,
    path: String,
    buf: Vec<u8>,
    offset: usize,
    paused: bool,
    seq: u64,
    control: &'a mut dyn FnMut() -> Control,
    emit: &'a mut dyn FnMut(Progress) -> Result<Option<String>>,
    permission: PermissionPolicy,
    steering: Option<&'static str>,
}
fn response(request: &Value, permission: PermissionPolicy) -> Value {
    let id = &request["id"];
    if request["method"] == "session/request_permission" {
        let option = request["params"]["options"]
            .as_array()
            .and_then(|a| a.iter().find(|o| o["kind"] == "allow_once"))
            .and_then(|o| o["optionId"].as_str())
            .filter(|_| permission != PermissionPolicy::Decline);
        let outcome = match option {
            Some(s) => json!({"outcome":"selected","optionId":s}),
            None => json!({"outcome":"cancelled"}),
        };
        return json!({"jsonrpc":"2.0","id":id,"result":{"outcome":outcome}});
    }
    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unsupported ACP client method"}})
}
impl Reply {
    // A JSON-RPC internal error alone says nothing about the native turn.
    fn transport_error(&self, error: &Value) -> bool {
        self.transport_ended && error["code"] == -32603
    }
    fn update(&mut self, params: &Value, emit: &mut dyn FnMut(Progress)) -> Result<()> {
        if params["sessionId"] != self.session {
            return Ok(());
        }
        let u = &params["update"];
        let report_on_tool = self.adapter.is_some_and(|a| a.id == "mcode");
        match u["sessionUpdate"].as_str() {
            Some("_dsh/transport_error") if self.adapter.is_some_and(|a| a.id == "dsh") => {
                self.transport_ended = true;
            }
            Some("agent_message_chunk") if u["content"]["type"] == "text" => {
                if let Some(text) = u["content"]["text"].as_str() {
                    // A tool boundary or a new message starts a separate assistant reply.
                    let id = u["messageId"].as_str();
                    if self.after_tool
                        || (id.is_some()
                            && self.last_message.is_some()
                            && self.last_message.as_deref() != id)
                    {
                        let already_reported = self.after_tool && report_on_tool;
                        if !already_reported && !self.answer.trim().is_empty() {
                            emit(Progress::Report(std::mem::take(&mut self.answer)));
                        }
                        self.answer.clear();
                    }
                    self.after_tool = false;
                    self.last_message = id.map(str::to_owned);
                    if self.answer.len() + text.len() > 16 * 1024 * 1024 {
                        return Err("oversized ACP answer".into());
                    }
                    self.answer.push_str(text);
                }
            }
            Some("tool_call" | "tool_call_update") => {
                let update = u["sessionUpdate"] == "tool_call_update";
                let call_id = u["toolCallId"]
                    .as_str()
                    .filter(|s| s.len() <= 256)
                    .map(str::to_owned);
                let status = match u["status"].as_str() {
                    Some("pending") => Some(ToolStatus::Pending),
                    Some("in_progress") => Some(ToolStatus::InProgress),
                    Some("completed") => Some(ToolStatus::Completed),
                    Some("failed") => Some(ToolStatus::Failed),
                    _ => None,
                };
                if update && status.is_none() {
                    return Ok(());
                }
                if !update {
                    // MiniMax can run many tools before its next text chunk. Keep the
                    // answer available in case this was also the last public text.
                    if report_on_tool && !self.after_tool && !self.answer.trim().is_empty() {
                        emit(Progress::Report(self.answer.clone()));
                    }
                    self.after_tool = true;
                }
                let kind = u["kind"]
                    .as_str()
                    .or_else(|| {
                        call_id
                            .as_ref()
                            .and_then(|id| self.tools.get(id))
                            .map(String::as_str)
                    })
                    .unwrap_or("tool")
                    .chars()
                    .take(64)
                    .collect::<String>();
                if let Some(id) = &call_id {
                    if matches!(status, Some(ToolStatus::Completed | ToolStatus::Failed)) {
                        self.tools.remove(id);
                    } else if !update {
                        self.tools.insert(id.clone(), kind.clone());
                    }
                }
                emit(Progress::Tool(ToolEvent {
                    kind,
                    call_id,
                    status,
                    update,
                }));
            }
            _ => {
                if let Some(adapter) = self.adapter {
                    (adapter.update)(u, &mut self.usage)
                }
            }
        }
        Ok(())
    }
}
impl Connection<'_> {
    fn write(&self, message: Value) -> Result<()> {
        self.adx.invoke(
            self.env,
            "process.send_stdin",
            json!({"command_id":self.id,"data":format!("{message}\n"),"eof":false}),
            10,
        )?;
        Ok(())
    }
    fn call(
        &mut self,
        method: &str,
        params: Value,
        mut stream: Option<&mut Reply>,
    ) -> Result<Value> {
        self.seq += 1;
        if stream.is_some() && (self.control)() == Control::Stop {
            return Err("stopped before prompt".into());
        }
        if let Some(reply) = stream.as_ref() {
            (self.emit)(Progress::Ready(reply.session.clone()))?;
        }
        let mut cancelling = None::<std::time::Instant>;
        let mut outstanding = None;
        let mut serial = 0_u64;
        let mut deferred = false;
        let mut finished = None;
        self.write(json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params}))?;
        if stream.is_some() {
            (self.emit)(Progress::Sent)?;
        }
        loop {
            let action = (self.control)();
            if action == Control::Stop && cancelling.is_none() && finished.is_none() {
                let Some(r) = stream.as_ref() else {
                    return Err("stopped before prompt".into());
                };
                self.write(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":r.session}}))?;
                cancelling = Some(std::time::Instant::now());
            }
            if cancelling.is_some_and(|t| t.elapsed() > Duration::from_secs(5)) {
                return Err("no ACP cancellation acknowledgement".into());
            }
            if self.paused != (action == Control::Pause && cancelling.is_none()) {
                let signal = if self.paused { "CONT" } else { "STOP" };
                self.adx.check(
                    self.env,
                    &format!(
                        "grep -zqx CLI_EXEC_ID={} /proc/{}/environ && kill -{signal} -{}",
                        self.id, self.pid, self.pid
                    ),
                )?;
                self.paused = !self.paused;
                if cancelling.is_none() {
                    (self.emit)(if self.paused {
                        Progress::Paused
                    } else {
                        Progress::Resumed
                    })?;
                }
            }
            let state = self.adx.invoke(
                self.env,
                "process.poll",
                json!({"command_id":self.id,"wait_timeout":0.35}),
                10,
            )?;
            let mut changed = false;
            let mut result = None;
            loop {
                let chunk = self.adx.invoke(
                    self.env,
                    "file.read_chunk",
                    json!({"path":self.path,"offset":self.offset,"limit":65536}),
                    10,
                )?;
                let bytes = hex::decode(chunk["data"].as_str().ok_or("missing ACP output")?)?;
                self.offset += bytes.len();
                for part in bytes.split_inclusive(|b| *b == b'\n') {
                    self.buf.extend_from_slice(part);
                    if self.buf.len() > 16 * 1024 * 1024 {
                        return Err("oversized ACP frame".into());
                    }
                    if !self.buf.ends_with(b"\n") {
                        continue;
                    }
                    let msg: Value = serde_json::from_slice(&self.buf)?;
                    self.buf.clear();
                    if msg["method"].is_string() {
                        if msg.get("id").is_some() {
                            self.write(response(&msg, self.permission))?;
                        } else if msg["method"] == "session/update"
                            && let Some(r) = stream.as_deref_mut()
                        {
                            let mut updates = Vec::new();
                            r.update(&msg["params"], &mut |e| updates.push(e))?;
                            for update in updates {
                                (self.emit)(update)?;
                            }
                            changed |=
                                msg["params"]["update"]["sessionUpdate"] == "agent_message_chunk";
                        }
                    } else if outstanding.is_some() && msg["id"].as_str() == outstanding.as_deref()
                    {
                        let accepted = msg["result"]["outcome"] == "injected"
                            || msg["result"]["mode"] == "steered";
                        if !accepted
                            && msg["error"].is_null()
                            && msg["result"]["outcome"] != "promptRequired"
                        {
                            return Err("unknown ACP steering outcome".into());
                        }
                        (self.emit)(Progress::Receipt(accepted))?;
                        deferred = !accepted;
                        outstanding = None;
                    } else if msg["id"] == self.seq {
                        if let Some(error) = msg.get("error") {
                            if method == "session/prompt"
                                && stream.as_ref().is_some_and(|r| r.transport_error(error))
                            {
                                return Err(sessions::Error::ModelTransport.into());
                            }
                            return Err(format!(
                                "ACP {method} error {}",
                                error["code"].as_i64().unwrap_or_default()
                            )
                            .into());
                        }
                        result = Some(msg.get("result").ok_or("missing ACP result")?.clone());
                    }
                }
                if bytes.is_empty() || chunk["eof"] == true {
                    break;
                }
            }
            if let Some(r) = stream.as_ref()
                && changed
            {
                (self.emit)(Progress::Text(r.answer.clone()))?;
            }
            if let Some(v) = result {
                finished = Some((v, std::time::Instant::now()));
            }
            if outstanding.is_none() {
                if let Some((v, _)) = finished {
                    return Ok(v);
                }
            } else if finished
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(5))
            {
                return Err("ACP steering receipt missing".into());
            }
            if let Some(r) = stream.as_ref()
                && !self.paused
                && cancelling.is_none()
                && finished.is_none()
            {
                let ready = self.steering.is_some() && outstanding.is_none() && !deferred;
                if let Some(text) = (self.emit)(Progress::Poll(ready))?
                    && ready
                    && let Some(route) = self.steering
                {
                    serial += 1;
                    let id = format!("steer-{serial}");
                    let params = if route == "_session/steering" {
                        json!({"sessionId":r.session,"prompt":[{"type":"text","text":text}],"_meta":{"steering":{"idleBehavior":"promptRequired"}}})
                    } else {
                        json!({"sessionId":r.session,"text":text})
                    };
                    self.write(json!({"jsonrpc":"2.0","id":id,"method":route,"params":params}))?;
                    outstanding = Some(id);
                }
            }
            if state["running"] != true {
                // Execd may reach an explicit deadline during the blocking poll.
                if (self.control)() == Control::Stop {
                    return Err("cancelled".into());
                }
                return Err(
                    format!("ACP server exited during {method} ({})", state["exit_code"]).into(),
                );
            }
        }
    }
    fn prompt(&mut self, cli: &Cli<'_>, prompt: &str) -> Result<Reply> {
        let init = self.call(
            "initialize",
            json!({"protocolVersion":1,"clientCapabilities":{}}),
            None,
        )?;
        if init["protocolVersion"] != 1 {
            return Err("unsupported ACP version".into());
        }
        let caps = &init["agentCapabilities"];
        let adapter = adapters::adapter(cli.adapter).ok_or("unknown adapter")?;
        self.steering = adapter.steering_route(&init);
        let servers: Vec<_> = cli.mcp_servers.iter().map(McpServer::acp).collect();
        let mut params = json!({"cwd":cli.cwd,"mcpServers":servers});
        let method = if let Some(id) = cli.session {
            params["sessionId"] = json!(id);
            if caps["sessionCapabilities"]["resume"].is_object() {
                "session/resume"
            } else if caps["loadSession"] == true {
                "session/load"
            } else {
                return Err(sessions::Error::RecoveryRequired.into());
            }
        } else {
            "session/new"
        };
        let info = self.call(method, params, None).map_err(
            |err| -> Box<dyn std::error::Error + Send + Sync> {
                if cli.session.is_some() {
                    sessions::Error::RecoveryRequired.into()
                } else {
                    err
                }
            },
        )?;
        let sid = info["sessionId"]
            .as_str()
            .or(cli.session)
            .filter(|s| !s.is_empty())
            .ok_or("missing ACP session")?;
        if cli.session.is_some_and(|s| s != sid) {
            return Err(sessions::Error::RecoveryRequired.into());
        }
        let opts = info["configOptions"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let current = opts
            .iter()
            .find(|x| x["id"] == "model")
            .and_then(|x| x["currentValue"].as_str())
            .or_else(|| info["models"]["currentModelId"].as_str());
        let mut model = current.unwrap_or(cli.adapter).to_owned();
        if !cli.model.is_empty() {
            let value = (adapter.model_id)(current, cli.model);
            if current != Some(&value) {
                if opts.iter().any(|o| o["id"] == "model") {
                    self.call(
                        "session/set_config_option",
                        json!({"sessionId":sid,"configId":"model","value":value}),
                        None,
                    )?;
                } else {
                    self.call(
                        "session/set_model",
                        json!({"sessionId":sid,"modelId":value}),
                        None,
                    )?;
                }
            }
            model = cli.model.into();
        }
        // Model selection can change the available reasoning levels.
        if !cli.reasoning_effort.is_empty() {
            let receipt = self.call(
                "session/set_config_option",
                json!({"sessionId":sid,"configId":"reasoning_effort","value":cli.reasoning_effort}),
                None,
            )?;
            if !receipt["configOptions"].as_array().is_some_and(|options| {
                options.iter().any(|x| {
                    x["id"] == "reasoning_effort" && x["currentValue"] == cli.reasoning_effort
                })
            }) {
                return Err(
                    sessions::Error::Configuration(sessions::ConfigIssue::ReasoningEffort).into(),
                );
            }
        }
        (self.emit)(Progress::Capabilities(Negotiated {
            resume: caps["sessionCapabilities"]["resume"].is_object()
                || caps["loadSession"] == true,
            steering: self.steering.is_some(),
            http_mcp: caps["mcpCapabilities"]["http"].as_bool(),
            reasoning_effort: !adapter.efforts.is_empty()
                && (!cli.reasoning_effort.is_empty()
                    || opts.iter().any(|o| o["id"] == "reasoning_effort")),
        }))?;
        let mut r = Reply {
            adapter: Some(adapter),
            session: sid.into(),
            model,
            ..Default::default()
        };
        let end = self.call(
            "session/prompt",
            json!({"sessionId":sid,"prompt":[{"type":"text","text":prompt}]}),
            Some(&mut r),
        )?;
        r.stop_reason = serde_json::from_value(end["stopReason"].clone())
            .map_err(|_| "unconfirmed ACP stop reason")?;
        if r.stop_reason == StopReason::EndTurn && r.answer.trim().is_empty() {
            return Err("empty ACP reply".into());
        }
        r.usage.input_tokens = end["usage"]["inputTokens"]
            .as_u64()
            .or(r.usage.input_tokens);
        r.usage.output_tokens = end["usage"]["outputTokens"]
            .as_u64()
            .or(r.usage.output_tokens);
        Ok(r)
    }
}
impl Adx {
    pub fn send(
        &self,
        e: &Environment,
        cli: Cli<'_>,
        prompt: &str,
        control: impl FnMut() -> Control,
        mut emit: impl FnMut(Progress),
    ) -> Result<Reply> {
        self.drive(e, cli, prompt, control, |event| {
            emit(event);
            Ok(None)
        })
    }
    pub(crate) fn drive(
        &self,
        e: &Environment,
        mut cli: Cli<'_>,
        prompt: &str,
        mut control: impl FnMut() -> Control,
        mut emit: impl FnMut(Progress) -> Result<Option<String>>,
    ) -> Result<Reply> {
        let id = Uuid::new_v4().to_string();
        let path = format!("/tmp/{id}.jsonl");
        let cmd = format!("umask 077; exec >{path}; {}", cli.command()?);
        cli.envs["CLI_MODEL"] = json!(cli.model);
        cli.envs["HOME"] = json!(cli.home);
        cli.envs["PATH"] = json!("/usr/local/bin:/usr/bin:/bin");
        cli.envs["LANG"] = json!("C.UTF-8");
        cli.envs["CLI_EXEC_ID"] = json!(id);
        if control() == Control::Stop {
            return Err("cancelled".into());
        }
        let start = self.invoke(e, "process.start", cli.start_args(&id, &cmd), 20)?;
        let result = (|| {
            let pid = start["pid"]
                .as_u64()
                .filter(|pid| *pid > 1)
                .ok_or("missing process id")?;
            let mut connection = Connection {
                adx: self,
                env: e,
                id: id.clone(),
                pid,
                path: path.clone(),
                buf: Vec::new(),
                offset: 0,
                paused: false,
                seq: 0,
                steering: None,
                permission: cli.permission,
                control: &mut control,
                emit: &mut emit,
            };
            connection.prompt(&cli, prompt)
        })();
        let _ = self.invoke(
            e,
            "process.send_stdin",
            json!({"command_id":id,"data":"","eof":true}),
            5,
        );
        let finished = self.invoke(
            e,
            "process.poll",
            json!({"command_id":id,"wait_timeout":1.5}),
            5,
        );
        if !matches!(finished,Ok(ref v) if v["running"]==false) {
            let _ = self.invoke(e, "process.kill", json!({"command_id":id}), 10);
        }
        let _ = self.check(e, &format!("rm -f {path}"));
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mcode_reports_before_tools_without_repeating_at_the_next_text() {
        let mut reply = Reply {
            session: "s".into(),
            adapter: adapters::adapter("mcode"),
            ..Default::default()
        };
        let mut reports = vec![];
        for (kind, text) in [
            ("agent_message_chunk", "已"),
            ("agent_message_chunk", "验证"),
            ("tool_call", ""),
            ("tool_call", ""),
            ("agent_message_chunk", "完成"),
        ] {
            let params = json!({"sessionId":"s","update":{"sessionUpdate":kind,"kind":"execute","content":{"type":"text","text":text}}});
            reply
                .update(&params, &mut |event| {
                    if let Progress::Report(report) = event {
                        reports.push(report)
                    }
                })
                .unwrap();
            if kind == "tool_call" {
                assert_eq!(reports, ["已验证"]);
                assert_eq!(reply.answer, "已验证");
            }
        }
        assert_eq!(reports, ["已验证"]);
        assert_eq!(reply.answer, "完成");
    }
    #[test]
    fn updates_keep_only_public_assistant_text_for_the_current_session() {
        let mut r = Reply {
            session: "s".into(),
            ..Default::default()
        };
        let mut tools = Vec::new();
        for (sid, kind, text) in [
            ("s", "agent_message_chunk", "checking"),
            ("s", "tool_call", ""),
            ("s", "agent_message_chunk", "你"),
            ("s", "agent_thought_chunk", "hidden"),
            ("other", "agent_message_chunk", "ignored"),
            ("s", "agent_message_chunk", "好"),
        ] {
            let params = json!({"sessionId":sid,"update":{"sessionUpdate":kind,"kind":"execute","content":{"type":"text","text":text}}});
            r.update(&params, &mut |event| {
                if let Progress::Tool(name) = event {
                    tools.push(name.kind)
                }
            })
            .unwrap();
        }
        assert_eq!(r.answer, "你好");
        assert_eq!(tools, ["execute"]);
    }
    #[test]
    fn transport_requires_matching_dsh_terminal_event_and_prompt_error() {
        let error = json!({"code":-32603,"data":"sensitive"});
        for (adapter, session, known) in [
            ("dsh", "s", true),
            ("dsh", "other", false),
            ("codex", "s", false),
        ] {
            let mut r = Reply {
                session: "s".into(),
                adapter: adapters::adapter(adapter),
                ..Default::default()
            };
            assert!(!r.transport_error(&error));
            r.update(
                &json!({"sessionId":session,"update":{"sessionUpdate":"_dsh/transport_error"}}),
                &mut |_| {},
            )
            .unwrap();
            assert_eq!(r.transport_error(&error), known);
            assert!(!r.transport_error(&json!({"code":-32602})));
        }
    }
    #[test]
    fn dsh_counts_current_session_steps_and_ignores_context_occupancy() {
        let mut r = Reply {
            adapter: adapters::adapter("dsh"),
            session: "s".into(),
            ..Default::default()
        };
        for sid in ["s", "other", "s"] {
            r.update(&json!({"sessionId":sid,"update":{"sessionUpdate":"_dsh/usage","inputTokens":10,"cacheReadTokens":3,"cacheWriteTokens":2,"outputTokens":7}}), &mut |_|{}).unwrap();
        }
        r.update(&json!({"sessionId":"s","update":{"sessionUpdate":"usage_update","used":9000,"size":12000}}), &mut |_|{}).unwrap();
        assert_eq!(
            (r.usage.input_tokens, r.usage.output_tokens),
            (Some(30), Some(14))
        );
    }
    #[test]
    fn tool_updates_keep_correlation_without_raw_arguments() {
        let mut reply = Reply {
            session: "s".into(),
            ..Default::default()
        };
        let mut events = vec![];
        for update in [
            json!({"sessionUpdate":"tool_call","toolCallId":"a","kind":"execute","status":"pending","rawInput":"private"}),
            json!({"sessionUpdate":"tool_call_update","toolCallId":"a","rawOutput":"private"}),
            json!({"sessionUpdate":"tool_call_update","toolCallId":"a","status":"failed","rawOutput":"private"}),
            json!({"sessionUpdate":"tool_call","toolCallId":"b","kind":"read","status":"completed"}),
        ] {
            reply
                .update(&json!({"sessionId":"s","update":update}), &mut |event| {
                    if let Progress::Tool(t) = event {
                        events.push(t);
                    }
                })
                .unwrap();
        }
        assert_eq!(events.len(), 3);
        assert_eq!(events[1].status, Some(ToolStatus::Failed));
        assert_eq!(events[1].kind, "execute");
        assert_eq!(events[1].call_id.as_deref(), Some("a"));
        assert!(events[1].update);
        assert_eq!(events[2].status, Some(ToolStatus::Completed));
        assert!(!serde_json::to_string(&events).unwrap().contains("private"));
        assert!(reply.tools.is_empty());
    }
    #[test]
    fn permissions_are_single_use() {
        let mut request = json!({"id":"r","method":"session/request_permission","params":{"options":[{"kind":"allow_always","optionId":"always"}]}});
        assert_eq!(
            response(&request, PermissionPolicy::AllowOnce)["result"]["outcome"]["outcome"],
            "cancelled"
        );
        request["params"]["options"][0] = json!({"kind":"allow_once","optionId":"one"});
        assert_eq!(
            response(&request, PermissionPolicy::Decline)["result"]["outcome"]["outcome"],
            "cancelled"
        );
        let r = response(&request, PermissionPolicy::AllowOnce);
        assert_eq!(r["id"], "r");
        assert_eq!(r["result"]["outcome"]["optionId"], "one");
    }
    #[test]
    fn http_mcp_declaration_preserves_headers_without_debug_logging_them() {
        let server = McpServer {
            name: "example".into(),
            url: "http://localhost:8080/mcp".into(),
            headers: [("X-Test".to_owned(), "temporary".to_owned())].into(),
        };
        assert_eq!(
            server.acp(),
            json!({"type":"http","name":"example","url":"http://localhost:8080/mcp","headers":[{"name":"X-Test","value":"temporary"}]})
        );
        assert!(!format!("{server:?}").contains("temporary"));
    }
    #[test]
    fn servers_only() {
        for (name, cmd) in [
            ("codex", "codex-acp"),
            ("dsh", "--profile acp"),
            ("mcode", "mcode acp"),
        ] {
            let mut c = Cli {
                permission: PermissionPolicy::Decline,
                mcp_servers: &[],
                adapter: name,
                home: "/tmp/demo",
                model: "",
                reasoning_effort: "",
                cwd: "/tmp",
                session: None,
                envs: json!({}),
                credentials: vec![],
                timeout: None,
            };
            assert!(c.start_args("id", "test").get("timeout").is_none());
            c.timeout = Some(3600);
            assert_eq!(c.start_args("id", "test")["timeout"], 3600);
            let script = c.command().unwrap();
            assert!(!script.contains("full-access"));
            c.permission = PermissionPolicy::AllowOnce;
            assert!(!c.command().unwrap().contains("full-access"));
            c.permission = PermissionPolicy::TrustedSandbox;
            assert_eq!(
                c.command().unwrap().contains("full-access"),
                name != "mcode"
            );
            assert!(script.contains(cmd), "{name}");
            assert!(!script.contains("headless"));
        }
    }
}
