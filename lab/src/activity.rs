use managed_agents_sdk::sessions::{Event, EventKind, Message, MessageResult, Session, Usage};
use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[derive(Default, Serialize, Clone)]
pub struct Timeline {
    pub name: String,
    pub adapter: String,
    pub model: String,
    pub start: i64,
    pub end: Option<i64>,
    pub phase: String,
    pub tools: u32,
    pub usage: Usage,
    entries: VecDeque<(i64, String)>,
}

impl Timeline {
    fn push(&mut self, at: i64, message: &str) {
        if self.entries.len() >= 80 {
            self.entries.pop_front();
        }
        self.entries
            .push_back((at, message.chars().take(600).collect()));
    }
    fn record(&mut self, e: &Event) {
        let data = &e.data;
        match e.kind {
            EventKind::EnvironmentReady => self.push(e.at_ms, "沙箱就绪"),
            EventKind::ContextCreated => self.push(e.at_ms, "已创建执行器会话"),
            EventKind::PromptSent => {
                self.phase = "研究中".into();
                self.push(e.at_ms, "已提交研究任务");
            }
            EventKind::Report => {
                if let Some(text) = data["text"].as_str() {
                    self.push(e.at_ms, text)
                }
            }
            EventKind::Tool => {
                if data["update"] != true {
                    self.tools += 1;
                }
                let kind = match data["kind"].as_str().unwrap_or_default() {
                    "read" => "读取文件",
                    "edit" | "write" => "修改文件",
                    "execute" => "执行命令",
                    "search" => "搜索",
                    "fetch" => "获取内容",
                    "delete" => "删除文件",
                    "move" => "移动文件",
                    _ => "工具调用",
                };
                let status = match data["status"].as_str() {
                    Some("failed") => "失败",
                    Some("completed") => "完成",
                    Some("pending") => "等待",
                    Some("in_progress") => "执行中",
                    _ if data["update"] == true => return,
                    _ => "开始",
                };
                self.push(e.at_ms, &format!("{kind} · {status}"));
            }
            EventKind::TimedOut => self.push(e.at_ms, "已达到本轮研究时限"),
            EventKind::Failed | EventKind::Unknown | EventKind::Cancelled => {
                self.push(e.at_ms, "执行器未正常完成")
            }
            _ => {}
        }
    }
}
#[derive(Default)]
pub struct Monitor(Mutex<Timeline>);
impl Monitor {
    pub fn edit(&self, f: impl FnOnce(&mut Timeline)) {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
    pub fn snapshot(&self) -> Timeline {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn begin(&self, name: &str, adapter: &str) {
        self.edit(|t| {
            *t = Timeline {
                name: name.into(),
                adapter: adapter.into(),
                start: now(),
                ..Default::default()
            };
        });
        self.stage("准备中", "准备工作区和初始代码")
    }
    pub fn stage(&self, phase: &str, text: &str) {
        self.edit(|t| {
            t.phase = phase.into();
            t.push(now(), text)
        })
    }
    pub fn finish(&self, message: Option<&str>) {
        if let Some(text) = message {
            self.stage("已完成", text)
        } else {
            self.stage("未完成", "本轮未完成，保留原版本")
        }
        self.edit(|t| t.end = Some(now()))
    }
    pub async fn watch(
        &self,
        s: &Session,
        msg: &Message,
    ) -> managed_agents_sdk::Result<MessageResult> {
        let mut feed = s.subscribe(None)?;
        let receipt = s.submit(msg).await?;
        while let Some(event) = feed.recv().await {
            let e = event?;
            if e.request_id.as_ref() != Some(&receipt.request_id) {
                continue;
            }
            self.edit(|t| t.record(&e));
            if matches!(
                e.kind,
                EventKind::Completed
                    | EventKind::Failed
                    | EventKind::Unknown
                    | EventKind::TimedOut
                    | EventKind::Cancelled
            ) {
                let r = s.result(&receipt.request_id)?;
                self.edit(|t| {
                    t.model.clone_from(&r.output.model);
                    t.usage = r.output.usage;
                });
                return Ok(r);
            }
        }
        Err("session ended without result".into())
    }
}

// Recover only the latest public SDK events per seat, never raw prompts or replies.
pub(super) async fn restore(coach: &super::Coach) -> managed_agents_sdk::Result<()> {
    for row in coach.client.activity(64).await? {
        let Some(seat) = (0..4).find(|i| super::agent_id(*i) == row.agent) else {
            continue;
        };
        let monitor = &coach.monitors[seat];
        if monitor.snapshot().start != 0 {
            continue;
        }
        let session = coach.client.get_session(row.session)?;
        let profile = session.profile()?;
        let mut t = Timeline {
            start: row.started * 1000,
            end: Some(row.started * 1000 + row.elapsed_ms),
            adapter: profile.adapter_id().to_owned(),
            model: row.model,
            name: profile
                .instructions
                .strip_prefix("你是研究员「")
                .and_then(|s| s.split_once("」。"))
                .map(|(name, _)| name.to_string())
                .unwrap_or_default(),
            ..Default::default()
        };
        let mut cursor = None;
        loop {
            let page = session.events_after(cursor).await?;
            for e in &page {
                if e.request_id.as_deref() == Some(&row.request) {
                    t.record(e)
                }
                cursor = Some(e.id);
            }
            if page.len() < 100 {
                break;
            }
        }
        if let Ok(r) = session.result(&row.request) {
            t.usage = r.output.usage;
            t.model = r.output.model;
        }
        t.phase = match row.status.as_str() {
            "done" => "已结束",
            "cancelled" => "已中断",
            _ => "未完成",
        }
        .into();
        monitor.edit(|v| *v = t);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn public_events_only_and_no_duplicate_count() {
        let mut t = Timeline::default();
        for (kind, data) in [
            (EventKind::Message, json!({"text":"private"})),
            (EventKind::Report, json!({"text":"hello"})),
            (
                EventKind::Tool,
                json!({"kind":"execute","status":"in_progress","call_id":"private"}),
            ),
            (
                EventKind::Tool,
                json!({"kind":"execute","status":"completed","update":true}),
            ),
        ] {
            t.record(&Event {
                id: 1,
                session_id: 1,
                at_ms: 1,
                kind,
                data,
                request_id: None,
            });
        }
        assert_eq!(t.tools, 1);
        assert_eq!(t.entries.len(), 3);
        assert!(!serde_json::to_string(&t).unwrap().contains("private"));
    }
}
