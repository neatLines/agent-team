use super::*;
use serde::{Deserialize, Serialize};

#[derive(Deserialize, Serialize)]
pub struct Finding {
    pub only: bool,
    pub claim: String,
    pub evidence: String,
    pub scope: String,
    #[serde(default)]
    pub next: String,
}

impl Finding {
    pub fn parse(text: &str) -> Option<Self> {
        let f: Self = serde_json::from_str(text).ok()?;
        [&f.claim, &f.evidence, &f.scope]
            .iter()
            .all(|s| !s.trim().is_empty())
            .then_some(f)
    }
}

// Only explicit contributions are shared across seats. Never include private reports or code.
pub fn digest(rounds: &[[Value; 4]]) -> String {
    let mut notes = String::new();
    for (i, round) in rounds.iter().enumerate().rev() {
        for (seat, result) in round.iter().enumerate() {
            if let Some(finding) = result.get("knowledge").filter(|v| v.is_object()) {
                let author = result["researcher"]["name"].as_str().unwrap_or("未知");
                notes.push_str(&format!(
                    "## 第 {} 轮 · {} 号 · {}\n",
                    i + 1,
                    seat + 1,
                    author
                ));
                for (key, label) in [
                    ("claim", "结论或假设"),
                    ("evidence", "依据"),
                    ("scope", "适用范围与局限"),
                    ("next", "待验证问题"),
                ] {
                    if let Some(value) = finding[key].as_str().filter(|s| !s.is_empty()) {
                        notes.push_str(&format!("- {label}：{value}\n"));
                    }
                }
                notes.push('\n');
            }
        }
    }
    if notes.is_empty() {
        notes.push_str("暂无研究发现。\n")
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requires_an_explicit_mode_and_evidence() {
        for only in [true, false] {
            let mut content =
                json!({"claim":"假设","evidence":"配对实验","scope":"有限样本","only":only});
            let finding = Finding::parse(&content.to_string()).unwrap();
            assert_eq!(finding.only, only);
            content["evidence"] = json!(" ");
            assert!(Finding::parse(&content.to_string()).is_none());
        }
        assert!(Finding::parse(r#"{"claim":"a","evidence":"b","scope":"c"}"#).is_none());
    }
    #[test]
    fn share_only_the_contribution() {
        let mut batch: [Value; 4] = Default::default();
        batch[1] = json!({"researcher":{"name":"星云"},"note":"报告全文","knowledge":{"claim":"可验证假设","evidence":"测试","scope":"条件","only":true}});
        let s = digest(&[batch]);
        assert!(s.contains("第 1 轮 · 2 号 · 星云") && s.contains("可验证假设"));
        assert!(!s.contains("报告全文"));
    }
}
