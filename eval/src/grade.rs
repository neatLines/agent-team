use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Suite {
    pub name: String,
    pub cases: Vec<Case>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub name: String,
    pub messages: Vec<String>,
    pub judge: Judge,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Judge {
    Text { expected: String },
    Json { expected: Value },
    Javascript { starter: String, checks: Vec<Check> },
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    name: String,
    input: Value,
    expected: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum Verdict {
    Passed,
    Failed(Vec<String>),
    Error(String),
    Unknown,
    TimedOut,
    Cancelled,
}
impl Verdict {
    pub fn scored(&self) -> bool {
        matches!(self, Self::Passed | Self::Failed(_))
    }
    pub fn passed(&self) -> bool {
        matches!(self, Self::Passed)
    }
}

pub fn builtins() -> Result<Vec<Suite>, String> {
    [
        include_str!("../suites/answers.json"),
        include_str!("../suites/agent.json"),
    ]
    .into_iter()
    .map(|body| {
        let suite: Suite = serde_json::from_str(body).map_err(|e| e.to_string())?;
        suite.validate()?;
        Ok(suite)
    })
    .collect()
}

pub fn valid_name(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 80
}

impl Suite {
    pub fn validate(&self) -> Result<(), String> {
        if !valid_name(&self.name) || !(1..=50).contains(&self.cases.len()) {
            return Err("题集需要名称和 1 至 50 道题".into());
        }
        let mut names = HashSet::new();
        for case in &self.cases {
            if !valid_name(&case.name) || !names.insert(case.name.trim()) {
                return Err("题目名称不能为空、重复或超过 80 字".into());
            }
            if !(1..=8).contains(&case.messages.len())
                || case
                    .messages
                    .iter()
                    .any(|m| m.trim().is_empty() || m.len() > 16000)
            {
                return Err("每题需要 1 至 8 条非空消息，每条最多 16000 字节".into());
            }
            if let Judge::Javascript { starter, checks } = &case.judge {
                let mut seen = HashSet::new();
                if starter.trim().is_empty()
                    || checks.is_empty()
                    || checks
                        .iter()
                        .any(|c| !valid_name(&c.name) || !seen.insert(&c.name))
                {
                    return Err("代码题需要初始代码和名称唯一的检查项".into());
                }
                if case.judge.command().is_none_or(|c| c.len() > 2048) {
                    return Err("测试输入超出沙箱命令长度，请拆分题目".into());
                }
            }
        }
        Ok(())
    }
}

impl Judge {
    pub fn answer(&self, text: &str) -> Verdict {
        let mismatch = match self {
            Self::Text { expected } if text.trim() == expected.trim() => return Verdict::Passed,
            Self::Text { .. } => "文本与期望值不符",
            Self::Json { expected } => match serde_json::from_str::<Value>(text) {
                Ok(got) if got == *expected => return Verdict::Passed,
                Ok(_) => "JSON 内容与期望值不符",
                Err(_) => "回复不是完整的 JSON",
            },
            Self::Javascript { .. } => return Verdict::Error("缺少沙箱测试结果".into()),
        };
        Verdict::Failed(vec![mismatch.into()])
    }

    // Only inputs enter the sandbox, after the last agent response. Never run
    // submitted code in this process or interpolate case data as shell syntax.
    pub fn command(&self) -> Option<String> {
        let Self::Javascript { checks, .. } = self else {
            return None;
        };
        let inputs = Value::Array(checks.iter().map(|c| c.input.clone()).collect());
        let data = STANDARD.encode(inputs.to_string());
        Some(format!(
            r#"command -v node >/dev/null && command -v timeout >/dev/null || exit 127
timeout 8s node --input-type=module -e '
import {{solve}} from "./solution.mjs";
const inputs=JSON.parse(Buffer.from("{data}","base64").toString());
const out=[];
for(const i of inputs){{
 const v=await solve(i);
 if(v===undefined || (typeof v==="number"&&!Number.isFinite(v))) process.exit(1);
 out.push(v);
}}
console.log(JSON.stringify(out));'"#
        ))
    }

    pub fn code(&self, exit: i32, stdout: &str) -> Verdict {
        let Self::Javascript { checks, .. } = self else {
            return Verdict::Error("评分器不匹配".into());
        };
        match exit {
            0 => (),
            127 => return Verdict::Error("镜像缺少 Node.js 或 timeout".into()),
            124 => return Verdict::Failed(vec!["代码执行超过 8 秒".into()]),
            _ => return Verdict::Failed(vec![format!("代码执行失败，退出码 {exit}")]),
        }
        let Ok(values) =
            serde_json::from_str::<Vec<Value>>(stdout.lines().last().unwrap_or_default())
        else {
            return Verdict::Failed(vec!["未返回可解析的测试结果".into()]);
        };
        if values.len() != checks.len() {
            return Verdict::Failed(vec!["测试结果数量不符".into()]);
        }
        let failed: Vec<_> = checks
            .iter()
            .zip(values)
            .filter(|(c, v)| c.expected != *v)
            .map(|(c, _)| c.name.clone())
            .collect();
        if failed.is_empty() {
            Verdict::Passed
        } else {
            Verdict::Failed(failed)
        }
    }
}
