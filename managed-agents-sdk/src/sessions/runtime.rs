use super::native::{Checkpoint, Native};
use super::*;
use crate::{Adx, Cli, Interaction, Progress};
use serde_json::{Value, json};
use std::time::Instant;

pub(super) struct Execution {
    id: i64,
    sid: i64,
    key: String,
    profile: Profile,
    input: RunInput,
    prior: Option<Checkpoint>,
}

type Worker = tokio::task::JoinHandle<SdkResult<MessageResult>>;

fn identity(ctx: &RunContext) -> SdkResult<String> {
    let mut stable = ctx.clone();
    for server in &mut stable.mcp_servers {
        server.headers.clear();
    }
    serde_json::to_string(&stable).map_err(|_| ERR)
}

// Admission, deduplication and choosing the effective profile are a single transaction.
fn admit(db: &Db, sid: i64, input: &RunInput) -> SdkResult<(i64, Option<Execution>)> {
    admit_mode(db, sid, input, false)
}
pub(super) fn admit_mode(
    db: &Db,
    sid: i64,
    input: &RunInput,
    durable: bool,
) -> SdkResult<(i64, Option<Execution>)> {
    if input.request_id.trim().is_empty() || input.message.trim().is_empty() {
        return Err(Error::Invalid);
    }
    let context = identity(&input.context)?;
    let mut c = db.lock().map_err(|_| ERR)?;
    let tx = c.transaction().map_err(|_| ERR)?;
    let previous = tx
        .query_row(
            "SELECT r.id,r.message,c.body FROM runs r LEFT JOIN run_context c ON c.run=r.id
         WHERE r.sid=? AND r.request=?",
            params![sid, input.request_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|_| ERR)?;
    if let Some((id, msg, old)) = previous {
        if msg != input.message
            || old.map_or(input.context != RunContext::default(), |v| v != context)
        {
            return Err(Error::Conflict);
        }
        return Ok((id, None));
    }
    let a = live::idle(&tx, sid)?;
    let mut profile = events::snapshot(&tx, sid)?;
    profile.disabled = false;
    if profiles::get_profile(&tx, &a.id)?.disabled {
        return Err(Error::Forbidden);
    }
    let config = session::settings(&tx, sid)?;
    if config != input.context {
        return Err(Error::Conflict);
    }
    let prior = checkpoint(&tx, sid)?;
    let key = env_key(&tx, sid)?;
    let id = tx
        .query_row(
            "INSERT INTO runs(sid,request,message) VALUES(?,?,?) RETURNING id",
            params![sid, input.request_id, input.message],
            |row| row.get(0),
        )
        .map_err(|_| ERR)?;
    tx.execute(
        "INSERT INTO message_results(run,state) VALUES(?,'pending')",
        [id],
    )
    .map_err(|_| ERR)?;
    tx.execute("INSERT INTO run_context VALUES(?,?)", params![id, context])
        .map_err(|_| ERR)?;
    tx.execute("INSERT INTO live(run) VALUES(?)", [id])
        .map_err(|_| ERR)?;
    if durable {
        tx.execute("INSERT INTO durable_jobs(run) VALUES(?)", [id])
            .map_err(|_| ERR)?;
        tx.commit().map_err(|_| ERR)?;
        return Ok((id, None));
    }
    tx.commit().map_err(|_| ERR)?;
    Ok((
        id,
        Some(Execution {
            id,
            sid,
            key,
            profile,
            input: input.clone(),
            prior,
        }),
    ))
}

fn checkpoint(tx: &Connection, sid: i64) -> SdkResult<Option<Checkpoint>> {
    tx.query_row("SELECT body FROM checkpoints WHERE sid=?", [sid], |r| {
        r.get::<_, String>(0)
    })
    .optional()
    .map_err(|_| ERR)?
    .map(|body| serde_json::from_str(&body).map_err(|_| Error::RecoveryRequired))
    .transpose()
}

// The session remains busy from admission through finish, so its settings and checkpoint
// cannot change while the task is queued. Never persist a second copy of auth headers.
pub(super) fn claim(db: &Db) -> SdkResult<Option<Execution>> {
    let mut c = db.lock().map_err(|_| ERR)?;
    let tx = c.transaction().map_err(|_| ERR)?;
    let row = tx
        .query_row(
            "SELECT r.id,r.sid,r.request,r.message FROM durable_jobs d
        JOIN runs r ON r.id=d.run JOIN message_results p ON p.run=r.id
        JOIN run_controls c ON c.run=r.id
        WHERE d.claimed=0 AND p.state='pending' AND c.phase='pending' ORDER BY r.id LIMIT 1",
            [],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()
        .map_err(|_| ERR)?;
    let Some((id, sid, request_id, message)) = row else {
        return Ok(None);
    };
    let mut profile = events::snapshot(&tx, sid)?;
    let agent: String = tx
        .query_row("SELECT agent FROM sessions WHERE id=?", [sid], |r| r.get(0))
        .map_err(|_| ERR)?;
    profile.disabled = profiles::get_profile(&tx, &agent)?.disabled;
    let job = Execution {
        id,
        sid,
        key: env_key(&tx, sid)?,
        profile,
        prior: checkpoint(&tx, sid)?,
        input: RunInput {
            request_id,
            message,
            context: session::settings(&tx, sid)?,
        },
    };
    tx.execute("UPDATE durable_jobs SET claimed=1 WHERE run=?", [id])
        .map_err(|_| ERR)?;
    tx.commit().map_err(|_| ERR)?;
    Ok(Some(job))
}

impl Execution {
    pub(super) fn perform(self, db: &Db, listener: crate::Listener) -> SdkResult<MessageResult> {
        let outcome = if self.profile.disabled {
            Outcome::Error(Error::Forbidden)
        } else {
            self.invoke(db, listener)
        };
        self.finish(db, outcome)
    }
}

pub(super) fn start(
    db: Db,
    sid: i64,
    input: &RunInput,
    listener: crate::Listener,
) -> SdkResult<(i64, Option<Worker>)> {
    let (id, execution) = admit(&db, sid, input)?;
    let worker =
        execution.map(|job| tokio::task::spawn_blocking(move || job.perform(&db, listener)));
    Ok((id, worker))
}

pub(super) async fn send(
    db: Db,
    sid: i64,
    input: &RunInput,
    listener: crate::Listener,
) -> SdkResult<MessageResult> {
    let (id, worker) = start(db.clone(), sid, input, listener)?;
    if let Some(worker) = worker {
        return worker.await.map_err(|_| ERR)?;
    }
    let c = db.lock().map_err(|_| ERR)?;
    saved_result(&c, id, sid)
}

impl Session {
    /// Read the original terminal result by input ID, independent of subsequent configuration changes.
    /// Pending inputs return Conflict. This read never admits work.
    pub fn result(&self, request_id: &str) -> SdkResult<MessageResult> {
        let c = self.client.db.lock().map_err(|_| ERR)?;
        let id = c
            .query_row(
                "SELECT id FROM runs WHERE sid=? AND request=?",
                params![self.id, request_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| ERR)?
            .ok_or(Error::NotFound)?;
        saved_result(&c, id, self.id)
    }
}

fn saved_result(c: &Connection, id: i64, sid: i64) -> SdkResult<MessageResult> {
    let (state, body, request_id, message): (String, Option<String>, String, String) = c
        .query_row(
            "SELECT state,result,request,message FROM message_results JOIN runs ON runs.id=run
             WHERE run=? AND sid=?",
            params![id, sid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|_| ERR)?;
    match state.as_str() {
        "done" => Ok(MessageResult {
            session_id: sid,
            request_id,
            message,
            output: serde_json::from_str(&body.ok_or(ERR)?).map_err(|_| ERR)?,
        }),
        "pending" | "cancelling" => Err(Error::Conflict),
        "cancelled" => Err(Error::Cancelled),
        "timed_out" => Err(Error::TimedOut),
        "unknown" => Err(Error::Unknown),
        "failed" => {
            let data: Value =
                serde_json::from_str(body.as_deref().unwrap_or("{}")).map_err(|_| ERR)?;
            match data["reason"].as_str() {
                Some("recovery_required") => Err(Error::RecoveryRequired),
                Some("environment") => Err(Error::Environment),
                Some("disabled") => Err(Error::Forbidden),
                Some("model_transport") => Err(Error::ModelTransport),
                Some("harness_stopped") => Err(Error::Stopped(
                    serde_json::from_value(data["stop_reason"].clone()).map_err(|_| ERR)?,
                )),
                _ if data.get("issue").is_some() => Err(Error::Configuration(
                    serde_json::from_value(data["issue"].clone()).map_err(|_| ERR)?,
                )),
                _ => Err(Error::Harness),
            }
        }
        _ => Err(Error::Harness),
    }
}

const RECOVERY: &str = r#"{"reason":"recovery_required"}"#;
enum Outcome {
    Confirmed(Box<crate::Reply>, Option<Checkpoint>),
    Error(Error),
    Transport(Checkpoint),
}

impl Execution {
    fn record(&self, db: &Db, kind: EventKind, data: Value) -> SdkResult<()> {
        let c = db.lock().map_err(|_| ERR)?;
        events::record(&c, self.sid, Some(&self.input.request_id), kind, data)
    }

    fn tool(&self, db: &Db, name: &str, detail: &str) -> SdkResult<()> {
        db.lock()
            .map_err(|_| ERR)?
            .execute(
                "UPDATE live SET tools=json_insert(tools,'$[#]',json(?)) WHERE run=?",
                params![json!({"name":name,"detail":detail}).to_string(), self.id],
            )
            .map_err(|_| ERR)?;
        Ok(())
    }

    fn invoke(&self, db: &Db, mut listener: crate::Listener) -> Outcome {
        let adapter = self.profile.adapter_id();
        let start = Instant::now();
        let plan = match plan::resolve(&db.runtime, &self.profile, &self.input.context) {
            Ok(plan) => plan,
            Err(error) => return Outcome::Error(error),
        };
        let limit = plan.timeout_seconds;
        let ctx = &self.input.context;
        let mut ready = None;
        let mut acquired = false;
        let mut run = || -> crate::Result<Outcome> {
            let mut workspace = ctx.workspace.clone();
            let native = Native::prepare(
                &db.runtime,
                &self.key,
                &mut workspace,
                self.prior.as_ref(),
                &self.profile,
                ctx,
                &self.input.message,
            )?;
            let adx = Adx::from_env().map_err(|_| Error::Configuration(ConfigIssue::Adx))?;
            let (mut lease, reused) = lease::Lease::acquire(
                &db.runtime,
                &adx,
                &self.key,
                adapter,
                workspace,
                native.fresh_home.clone(),
            )
            .map_err(|_| Error::Environment)?;
            acquired = true;
            let env = &lease.env;
            self.tool(db, "environment", &env.id)?;
            self.tool(db, if reused { "reuse" } else { "create" }, adapter)?;
            self.record(
                db,
                EventKind::EnvironmentReady,
                json!({"id":env.id,"reused":reused,"cwd":ctx.workspace.cwd,
                    "workspace":native.workspace_status(self.prior.as_ref(),reused)}),
            )?;
            let mut envs = lease.envs();
            for server in &ctx.mcp_servers {
                if let Ok(url) = reqwest::Url::parse(&server.url)
                    && let Some(host) = url.host_str()
                    && host
                        .parse::<std::net::Ipv4Addr>()
                        .is_ok_and(|ip| ip.is_private())
                {
                    for key in ["NO_PROXY", "no_proxy"] {
                        if let Some(existing) = envs[key].as_str() {
                            envs[key] = json!(format!("{existing},{host}"));
                        }
                    }
                }
            }
            let cli = Cli {
                permission: db.runtime.permission,
                mcp_servers: &ctx.mcp_servers,
                model: &self.profile.model,
                reasoning_effort: &self.profile.reasoning_effort,
                adapter,
                home: &native.home,
                session: native.session.as_deref(),
                cwd: &ctx.workspace.cwd,
                credentials: lease.keys(),
                envs,
                timeout: limit,
            };
            let reply = adx.drive(
                env,
                cli,
                &native.prompt,
                || jobs::control(db, self.id, start.elapsed(), limit),
                |event| {
                    match event {
                        Progress::Capabilities(caps) => {
                            self.record(db, EventKind::Capabilities, json!(caps))?
                        }
                        Progress::Ready(sid) => {
                            native.ready(db, self.sid, &self.input.request_id, sid.clone())?;
                            ready = Some(sid);
                            self.tool(
                                db,
                                adapter,
                                if native.session.is_some() {
                                    "resumed"
                                } else {
                                    "created"
                                },
                            )?;
                        }
                        Progress::Sent => self.record(db, EventKind::PromptSent, json!({}))?,
                        Progress::Poll(can_steer) => {
                            let text = listener(Interaction::Poll { can_steer });
                            if can_steer && let Some(v) = &text {
                                self.record(
                                    db,
                                    EventKind::Steering,
                                    json!({"text":lease.redact(v.clone())?}),
                                )?;
                            }
                            return Ok(text);
                        }
                        Progress::Receipt(accepted) => {
                            self.record(
                                db,
                                if accepted {
                                    EventKind::Accepted
                                } else {
                                    EventKind::Deferred
                                },
                                json!({}),
                            )?;
                            listener(if accepted {
                                Interaction::Accepted
                            } else {
                                Interaction::Deferred
                            });
                        }
                        Progress::Report(text) => {
                            let safe = lease.redact(text)?;
                            self.record(db, EventKind::Report, json!({"text":safe}))?;
                            listener(Interaction::Report(safe));
                        }
                        Progress::Text(text) => {
                            let safe = lease.preview(text)?;
                            db.lock().map_err(|_| ERR)?.execute(
                                "UPDATE live SET text=? WHERE run=?",
                                params![safe, self.id],
                            )?;
                        }
                        Progress::Tool(mut event) => {
                            event.kind = lease.redact(event.kind)?;
                            event.call_id = event.call_id.map(|id| lease.redact(id)).transpose()?;
                            if !event.update {
                                self.tool(db, &event.kind, adapter)?;
                            }
                            self.record(db, EventKind::Tool, json!(event))?;
                        }
                        Progress::Paused => jobs::acknowledge(db, self.id, true),
                        Progress::Resumed => jobs::acknowledge(db, self.id, false),
                    }
                    Ok(None)
                },
            );
            let outcome = match reply {
                Ok(mut reply) => {
                    reply.answer = lease.redact(reply.answer.trim().into())?;
                    let checkpoint = native.confirm(reply.session.clone()).ok();
                    Outcome::Confirmed(Box::new(reply), checkpoint)
                }
                Err(e) if e.downcast_ref::<Error>() == Some(&Error::ModelTransport) => {
                    // The native turn ended, even though the task did not complete.
                    // If the marker write fails, leave the outcome unconfirmed.
                    let checkpoint = native.confirm(ready.clone().ok_or(Error::Unknown)?)?;
                    let _ = self.tool(db, "error", "model_transport");
                    Outcome::Transport(checkpoint)
                }
                Err(e) => return Err(e),
            };
            lease.home = Some(native.home);
            if lease.save(&db.runtime.bindings, &self.key, false).is_err() {
                let _ = self.tool(db, "cleanup", "pending");
            }
            let _ = self.tool(db, "idle", adapter);
            Ok(outcome)
        };
        let result = run();
        jobs::finish(db, self.id);
        match result {
            Ok(outcome) => outcome,
            Err(error) => {
                eprintln!("session execution failed: {error}");
                if acquired && lease::release(&db.runtime.bindings, &self.key).is_err() {
                    let _ = self.tool(db, "cleanup", "pending");
                }
                let reason = if ready.is_some() {
                    Error::Unknown
                } else if let Some(
                    e @ (Error::Configuration(_) | Error::Environment | Error::RecoveryRequired),
                ) = error.downcast_ref::<Error>()
                {
                    *e
                } else {
                    Error::Harness
                };
                let _ = self.tool(db, "error", &reason.to_string());
                Outcome::Error(reason)
            }
        }
    }

    fn finish(self, db: &Db, outcome: Outcome) -> SdkResult<MessageResult> {
        let mut c = db.lock().map_err(|_| ERR)?;
        let tx = c.transaction().map_err(|_| ERR)?;
        let (cancel, expired): (bool, bool) = tx
            .query_row(
                "SELECT state='cancelling',phase='timed_out' FROM message_results
             JOIN run_controls USING(run) WHERE run=?",
                [self.id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(|_| ERR)?;
        let duration_ms:i64 = tx.query_row(
            "SELECT max(0,cast((julianday('now')-started)*86400000 as integer)) FROM live WHERE run=?",
            [self.id],
            |r| r.get(0),
        ).map_err(|_|ERR)?;
        let confirmed = match &outcome {
            Outcome::Confirmed(reply, _) => Some((reply.stop_reason, reply.usage)),
            Outcome::Error(_) | Outcome::Transport(_) => None,
        };
        let acknowledged = matches!(confirmed, Some((StopReason::Cancelled, _)));
        let result = match outcome {
            Outcome::Confirmed(reply, checkpoint) => {
                if let Some(next) = checkpoint {
                    native::save(&tx, self.sid, &next)?;
                } else {
                    events::record(
                        &tx,
                        self.sid,
                        Some(&self.input.request_id),
                        EventKind::RecoveryRequired,
                        json!({"reason":"marker_unavailable"}),
                    )?;
                }
                tx.execute(
                    "UPDATE live SET model=?,input=?,output=? WHERE run=?",
                    params![
                        reply.model,
                        i64::try_from(reply.usage.input_tokens.unwrap_or_default())
                            .unwrap_or(i64::MAX),
                        i64::try_from(reply.usage.output_tokens.unwrap_or_default())
                            .unwrap_or(i64::MAX),
                        self.id
                    ],
                )
                .map_err(|_| ERR)?;
                if reply.stop_reason == StopReason::Cancelled {
                    Err(if expired {
                        Error::TimedOut
                    } else {
                        Error::Cancelled
                    })
                } else if reply.stop_reason != StopReason::EndTurn {
                    Err(Error::Stopped(reply.stop_reason))
                } else {
                    Ok(ModelOutput {
                        duration_ms: Some(u64::try_from(duration_ms).map_err(|_| ERR)?),
                        stop_reason: reply.stop_reason,
                        usage: reply.usage,
                        answer: reply.answer,
                        model: reply.model,
                    })
                }
            }
            Outcome::Transport(checkpoint) => {
                native::save(&tx, self.sid, &checkpoint)?;
                Err(if expired {
                    Error::TimedOut
                } else {
                    Error::ModelTransport
                })
            }
            Outcome::Error(_) if expired => Err(Error::TimedOut),
            Outcome::Error(e) if cancel && e != Error::Unknown => Err(Error::Cancelled),
            Outcome::Error(e) => Err(e),
        };
        let (state, mut body) = match &result {
            Ok(output) => (
                "done",
                Some(serde_json::to_string(output).map_err(|_| ERR)?),
            ),
            Err(Error::RecoveryRequired) => {
                events::record(
                    &tx,
                    self.sid,
                    Some(&self.input.request_id),
                    EventKind::RecoveryRequired,
                    json!({}),
                )?;
                ("failed", Some(RECOVERY.into()))
            }
            Err(Error::Configuration(issue)) => (
                "failed",
                Some(json!({"reason":"before_prompt","issue":issue}).to_string()),
            ),
            Err(Error::Environment) => {
                ("failed", Some(json!({"reason":"environment"}).to_string()))
            }
            Err(Error::Stopped(reason)) => (
                "failed",
                Some(json!({"reason":"harness_stopped","stop_reason":reason}).to_string()),
            ),
            Err(Error::Forbidden) => ("failed", Some(json!({"reason":"disabled"}).to_string())),
            Err(Error::ModelTransport) => (
                "failed",
                Some(json!({"reason":"model_transport"}).to_string()),
            ),
            Err(Error::Unknown) => (
                "unknown",
                Some(json!({"reason":"terminal_receipt_missing"}).to_string()),
            ),
            Err(Error::TimedOut) => (
                "timed_out",
                Some(json!({"cancel_confirmed":acknowledged}).to_string()),
            ),
            Err(Error::Cancelled) => (
                "cancelled",
                Some(json!({"cancel_confirmed":acknowledged}).to_string()),
            ),
            Err(_) => (
                "failed",
                Some(json!({"reason":"before_prompt"}).to_string()),
            ),
        };
        if result.is_err()
            && let Some((reason, usage)) = confirmed
        {
            let mut details: Value =
                serde_json::from_str(body.as_deref().ok_or(ERR)?).map_err(|_| ERR)?;
            details["stop_reason"] = json!(reason);
            details["usage"] = json!(usage);
            details["duration_ms"] = json!(duration_ms);
            body = Some(details.to_string());
        }
        tx.execute(
            "UPDATE live SET elapsed=?,text=? WHERE run=?",
            params![
                duration_ms,
                result
                    .as_ref()
                    .map(|o| o.answer.as_str())
                    .unwrap_or_default(),
                self.id
            ],
        )
        .map_err(|_| ERR)?;
        tx.execute(
            "UPDATE message_results SET state=?,result=? WHERE run=?",
            params![state, body, self.id],
        )
        .map_err(|_| ERR)?;
        tx.commit().map_err(|_| ERR)?;
        Ok(MessageResult {
            session_id: self.sid,
            request_id: self.input.request_id,
            message: self.input.message,
            output: result?,
        })
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
