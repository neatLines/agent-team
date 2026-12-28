use super::*;
#[cfg(test)]
mod tests {
    #[test]
    fn model_selection_is_native() {
        for adapter in ["pi", "dsh", "codex", "mcode"] {
            let mut cli = Cli {
                adapter,
                model: "",
                home: "/tmp/demo",
                session: Some("abc-123"),
                cwd: "/tmp",
                envs: json!({}),
                credentials: vec![],
                timeout: 30,
            };
            let default = cli.command().unwrap();
            assert!(!default.contains("--model") && !default.contains("model.yml"));
            cli.model = "example-model";
            let command = cli.command().unwrap();
            assert!(command.contains("abc-123"));
            if adapter == "dsh" {
                assert!(
                    command.contains("model.yml")
                        && command.find("--patch \"$HOME").unwrap()
                            < command.find("--permission-mode").unwrap()
                );
            } else {
                assert!(command.contains("--model 'example-model'"));
            }
        }
    }
    use super::*;
    #[test]
    fn mcode_events() {
        let mut reply = Reply::default();
        let mut tools = Vec::new();
        let usage = json!({"inputTokens":10,"outputTokens":5});
        for v in [
            json!({"type":"item.started","sessionId":"mvs_123","item":{"type":"tool_call","toolCall":{"name":"bash"}}}),
            json!({"type":"turn.completed","usage":usage}),
            json!({"type":"exec.completed","result":{"status":"succeeded","output":"ok","sessionId":"mvs_123","usage":usage,"model":{"modelId":"m"}}}),
        ] {
            reply
                .consume(&mut Vec::new(), format!("{v}\n").as_bytes(), &mut |p| {
                    if let Progress::Tool(name) = p {
                        tools.push(name)
                    }
                })
                .unwrap();
        }
        assert_eq!(tools, ["bash"]);
        assert!(valid_id(&reply.session));
        assert_eq!((reply.input, reply.output), (10, 5));
        assert_eq!(reply.model, "m");
        assert!(
            reply
                .consume(
                    &mut Vec::new(),
                    b"{\"type\":\"exec.completed\",\"result\":{\"status\":\"failed\"}}\n",
                    &mut |_| {}
                )
                .is_err()
        );
    }
    #[test]
    fn native_events() {
        for (start, end) in [
            (
                json!({"type":"session","id":"s"}),
                json!({"type":"message_end","message":{"role":"assistant","content":[{"type":"text","text":"你好"}]}}),
            ),
            (
                json!({"type":"session","sessionId":"s"}),
                json!({"type":"final","text":"你好"}),
            ),
            (
                json!({"type":"thread.started","thread_id":"s"}),
                json!({"type":"item.completed","item":{"type":"agent_message","text":"你好"}}),
            ),
            (
                json!({"type":"exec.started","sessionId":"s"}),
                json!({"type":"exec.completed","result":{"sessionId":"s","status":"succeeded","output":"你好"}}),
            ),
        ] {
            let mut r = Reply::default();
            let mut buf = Vec::new();
            for b in format!("{start}\n{end}\n").bytes() {
                r.consume(&mut buf, &[b], &mut |_| {}).unwrap()
            }
            assert_eq!(r.session, "s");
            assert_eq!(r.answer, "你好");
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Run,
    Pause,
    Stop,
}
pub enum Progress {
    Tool(String),
    Paused,
    Resumed,
}
#[derive(Default)]
pub struct Reply {
    pub session: String,
    pub answer: String,
    pub model: String,
    pub input: u64,
    pub output: u64,
}
impl Reply {
    fn consume(
        &mut self,
        buf: &mut Vec<u8>,
        bytes: &[u8],
        emit: &mut impl FnMut(Progress),
    ) -> Result<()> {
        for b in bytes {
            if *b != b'\n' {
                if buf.len() > 16 * 1024 * 1024 {
                    return Err("oversized CLI event".into());
                }
                buf.push(*b);
                continue;
            }
            let result = serde_json::from_slice::<Value>(buf);
            buf.clear();
            let Ok(v) = result else { continue };
            let m = &v["message"];
            let item = &v["item"];
            let mut usage = &Value::Null;
            match v["type"].as_str().unwrap_or_default() {
                "exec.completed" => {
                    let result = &v["result"];
                    if result["status"] != "succeeded" {
                        return Err("MiniMax Code execution failed".into());
                    }
                    self.session = result["sessionId"].as_str().unwrap_or_default().into();
                    self.answer = result["output"].as_str().unwrap_or_default().into();
                    if let Some(model) = result["model"]["modelId"].as_str() {
                        self.model = model.into();
                    }
                    // turn.completed already reported usage.
                }
                "session" => {
                    if let Some(id) = v["id"].as_str().or(v["sessionId"].as_str()) {
                        self.session = id.into()
                    }
                }
                "thread.started" => {
                    self.session = v["thread_id"].as_str().unwrap_or_default().into()
                }
                "item.started" if v["sessionId"].is_string() => {
                    if let Some(name) = item["toolCall"]["name"].as_str() {
                        emit(Progress::Tool(name.chars().take(64).collect()))
                    }
                }
                "tool_execution_start" | "item.started" => {
                    if let Some(name) = v["toolName"].as_str().or(item["type"].as_str()) {
                        emit(Progress::Tool(name.chars().take(64).collect()))
                    }
                }
                "final" => self.answer = v["text"].as_str().unwrap_or_default().into(),
                "item.completed" if item["type"] == "agent_message" => {
                    self.answer = item["text"].as_str().unwrap_or_default().into()
                }
                "message_end" if m["role"] == "assistant" => {
                    if let Some(model) = m["model"].as_str() {
                        self.model = model.into()
                    }
                    self.answer = m["content"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|x| x["type"] == "text")
                        .filter_map(|x| x["text"].as_str())
                        .collect();
                    usage = &m["usage"];
                }
                "status" if v["phase"] == "step_end" => usage = &v["usage"],
                "turn.completed" => usage = &v["usage"],
                _ => {}
            }
            let count = |keys: [&str; 3]| {
                keys.iter()
                    .find_map(|k| usage[*k].as_u64())
                    .unwrap_or_default()
            };
            self.input = self
                .input
                .saturating_add(count(["input", "input_tokens", "inputTokens"]));
            self.output =
                self.output
                    .saturating_add(count(["output", "output_tokens", "outputTokens"]));
        }
        Ok(())
    }
}
pub struct Cli<'a> {
    pub adapter: &'a str,
    pub model: &'a str,
    pub home: &'a str,
    pub session: Option<&'a str>,
    pub cwd: &'a str,
    pub envs: Value,
    pub credentials: Vec<&'a str>,
    pub timeout: u64,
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
    fn command(&self) -> Result<String> {
        let (dir, files, binary, resume, end) = match self.adapter {
            "pi" => (
                ".pi/agent",
                "models.json settings.json auth.json",
                r#"PI_SKIP_VERSION_CHECK=1 exec /app/node_modules/.bin/pi --print --mode json --session-dir "$HOME/sessions""#,
                " --session ",
                "",
            ),
            "dsh" => (
                ".dsh",
                ".credentials.yaml",
                "NARB_DISABLE_NATIVE_CACHE=1 exec /usr/local/bin/node /opt/dsh/lib/bin.js headless --patch /harness-config/cordis.patch.yml",
                " --session-id ",
                " --permission-mode danger-full-access --approval-policy never --json -",
            ),
            "mcode" => (
                ".minimax",
                "config.yaml",
                "exec /opt/mcode/node_modules/.bin/mcode exec --config /harness-config/config.yaml --input - --output-format stream-json --permission full",
                " --session ",
                "",
            ),
            "codex" => (
                ".codex",
                "auth.json config.toml",
                r#"CODEX_HOME="$HOME/.codex" exec /usr/local/bin/codex exec --json --skip-git-repo-check -c 'sandbox_mode="danger-full-access"'"#,
                " resume ",
                " -",
            ),
            _ => return Err("unsupported CLI".into()),
        };
        let args = match self.session {
            None => String::new(),
            Some(id) if valid_id(id) => format!("{resume}{id}"),
            _ => return Err("invalid session id".into()),
        };
        let mut setup = String::new();
        let mut model = String::new();
        if !self.model.is_empty() {
            if self.model.starts_with('-') || self.model.contains(['\0', '\n']) {
                return Err("invalid model".into());
            }
            if self.adapter == "dsh" {
                // DSH replaces the full plugin config. Preserve the native settings
                // inside the guest and override only the employee's model.
                setup=r#"node -e 'const yaml=require("/opt/dsh/node_modules/yaml"),fs=require("node:fs"),id="agent-default-model";const {config}=yaml.parse(fs.readFileSync("/harness-config/cordis.patch.yml","utf8")).findLast(p=>p.id===id);console.log(JSON.stringify([{id,config:{...config,model:process.env.CLI_MODEL}}]))' > "$HOME/model.yml"; "#.into();
                model = r#" --patch "$HOME/model.yml""#.into();
            } else {
                model = format!(" --model '{}'", self.model.replace('\'', "'\\''"));
            }
        }
        let vars = exports(&self.credentials)?;
        Ok(format!(
            r#"set -e; umask 077;
if test -d /skills; then
    mkdir -p "$HOME/.agents"
    if ! test -e "$HOME/.agents/skills" && ! test -L "$HOME/.agents/skills"; then
        ln -s /skills "$HOME/.agents/skills"
    fi
fi
d="$HOME/{dir}"; mkdir -p "$d"; for f in {files}; do if test -f "/harness-config/$f"; then ln -sfn "/harness-config/$f" "$d/$f"; fi; done; {setup}{vars}{binary}{model}{args}{end}"#
        ))
    }
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
impl Adx {
    pub fn send(
        &self,
        e: &Environment,
        mut cli: Cli<'_>,
        prompt: &str,
        mut control: impl FnMut() -> Control,
        mut emit: impl FnMut(Progress),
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
        let start=self.invoke(e,"process.start",json!({"command_id":id,"command":cmd,"envs":cli.envs,"cwd":cli.cwd,"want_stdin":true,"timeout":cli.timeout}),20)?;
        let result = (|| {
            let pid = start["pid"]
                .as_u64()
                .filter(|pid| *pid > 1)
                .ok_or("missing process id")?;
            self.invoke(
                e,
                "process.send_stdin",
                json!({"command_id":id,"data":prompt,"eof":true}),
                20,
            )?;
            let mut paused = false;
            let mut offset = 0;
            let mut buf = Vec::new();
            let mut reply = Reply {
                model: if cli.model.is_empty() {
                    cli.adapter
                } else {
                    cli.model
                }
                .into(),
                ..Default::default()
            };
            loop {
                let state = self.invoke(
                    e,
                    "process.poll",
                    json!({"command_id":id,"wait_timeout":0.6}),
                    10,
                )?;
                let active = state["running"].as_bool().ok_or("missing process state")?;
                if active {
                    let action = control();
                    if action == Control::Stop {
                        return Err("cancelled".into());
                    }
                    if paused != (action == Control::Pause) {
                        let signal = if paused { "CONT" } else { "STOP" };
                        self.check(e,&format!("grep -zqx CLI_EXEC_ID={id} /proc/{pid}/environ && kill -{signal} -{pid}"))?;
                        paused = !paused;
                        emit(if paused {
                            Progress::Paused
                        } else {
                            Progress::Resumed
                        });
                    }
                }
                loop {
                    let chunk = self.invoke(
                        e,
                        "file.read_chunk",
                        json!({"path":path,"offset":offset,"limit":65536}),
                        10,
                    )?;
                    let bytes = hex::decode(chunk["data"].as_str().ok_or("missing output")?)?;
                    offset += bytes.len();
                    reply.consume(&mut buf, &bytes, &mut emit)?;
                    if bytes.is_empty() || chunk["eof"] == true {
                        break;
                    }
                }
                if !active {
                    reply.consume(&mut buf, b"\n", &mut emit)?;
                    if state["exit_code"] != 0
                        || !valid_id(&reply.session)
                        || reply.answer.trim().is_empty()
                        || cli.session.is_some_and(|id| id != reply.session)
                    {
                        return Err(format!(
                            "{} exit {}, invalid or incomplete reply",
                            cli.adapter, state["exit_code"]
                        )
                        .into());
                    }
                    return Ok(reply);
                }
            }
        })();
        if result.is_err() {
            let _ = self.invoke(e, "process.kill", json!({"command_id":id}), 10);
        }
        let _ = self.check(e, &format!("rm -f {path}"));
        result
    }
}
