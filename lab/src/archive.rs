use super::*;
use managed_agents_sdk::Result as SdkResult;

pub struct Entry {
    id: Option<String>,
    note: Option<String>,
    knowledge_only: bool,
}

impl From<&Value> for Entry {
    fn from(candidate: &Value) -> Self {
        Self {
            knowledge_only: candidate["knowledge"]["only"] == true,
            id: candidate["id"].as_str().map(String::from),
            note: candidate["note"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(String::from),
        }
    }
}

// Build a private snapshot only from the experiment's completed rounds.
// Never mount the version store, which also contains other experiments and SDK state.
pub struct Snapshot(PathBuf);

impl Snapshot {
    pub fn create(
        root: &std::path::Path,
        input: &Input,
        read: impl Fn(&str) -> SdkResult<String>,
    ) -> SdkResult<Self> {
        let path = root.join("archive");
        fs::create_dir(&path)?;
        let snapshot = Self(path);
        let dir = &snapshot.0;
        fs::write(dir.join("findings.md"), input.findings.as_bytes())?;
        let mut index = String::from(
            "# 本席位研究档案\n\n路径均相对 /archive。本实验共享研究发现见 findings.md。历史报告与代码仅供参考，以当前任务规则为准。\n\n",
        );
        for (title, name, id) in [
            ("轮初榜首", "leader.mjs", &input.leader),
            ("最近有效候选", "previous.mjs", &input.prior),
        ] {
            if let Ok(code) = read(id) {
                fs::write(dir.join(name), code)?;
                index.push_str(&format!("- {title}：{name}\n"));
            }
        }
        let scores: BTreeMap<_, _> = input
            .context
            .iter()
            .flat_map(|c| &c.history)
            .map(|t| (t.round, t))
            .collect();
        index.push_str(
            "\n| 轮次 | 状态 | 训练均分 | 验证均分 | 报告 | 源码 |\n|---|---|---|---|---|---|\n",
        );
        for (i, entry) in input.archive.iter().enumerate().rev() {
            let round = i + 1;
            let report = if let Some(note) = &entry.note {
                let name = format!("round-{round}.md");
                fs::write(dir.join(&name), note)?;
                name
            } else {
                "—".into()
            };
            let code = if let Some(id) = &entry.id
                && let Ok(source) = read(id)
            {
                let name = format!("round-{round}.mjs");
                fs::write(dir.join(&name), source)?;
                name
            } else {
                "—".into()
            };
            let facts = match (entry.id.as_ref(), scores.get(&round)) {
                (None, _) if entry.knowledge_only => "研究发现 | — | —".to_string(),
                (None, _) => "无有效候选 | — | —".to_string(),
                (Some(_), Some(t)) => format!(
                    "{} | {:.2} | {:.2}",
                    if t.accepted { "采纳" } else { "未采纳" },
                    t.train,
                    t.validation
                ),
                _ => "有效候选 | — | —".to_string(),
            };
            index.push_str(&format!("| {round} | {facts} | {report} | {code} |\n"));
        }
        fs::write(dir.join("index.md"), index)?;
        Ok(snapshot)
    }

    pub fn mount(&self) -> Mount {
        Mount {
            source: self.0.to_string_lossy().into_owned(),
            target: "/archive".into(),
            readonly: true,
        }
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("Lab temporary archive cleanup: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_reports_are_optional_and_local_to_the_snapshot() {
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&root).unwrap();
        let mut input:Input=serde_json::from_value(json!({
            "researcher":{"adapter":"codex","name":"A","model":""},
            "seed":42,"seat":0,"parent":"base","prior":"a","leader":"b",
            "context":{"round":3,"leaderSeat":1,"scores":[1,2,1,1],
                "history":[{"round":1,"accepted":false,"train":-4,"validation":2,"report":"旧页面提供的错误记录"}]}
        })).unwrap();
        let note = "历史结论".repeat(401);
        input.archive = vec![
            Entry::from(&json!({"id":"a","note":note})),
            Entry::from(&json!({"error":"评测失败","note":"未通过的完整报告"})),
        ];
        let snapshot = Snapshot::create(&root, &input, |id| Ok(format!("code {id}"))).unwrap();
        assert!(snapshot.mount().readonly);
        let read = |name: &str| fs::read_to_string(root.join("archive").join(name)).unwrap();
        assert_eq!(read("round-1.md"), note);
        assert_eq!(read("round-2.md"), "未通过的完整报告");
        assert_eq!(read("round-1.mjs"), "code a");
        assert_eq!(read("leader.mjs"), "code b");
        assert!(!root.join("archive/round-2.mjs").exists());
        assert!(read("index.md").contains("未采纳 | -4.00 | 2.00"));
        assert!(read("index.md").contains("无有效候选"));
        for text in [
            "历史结论历史结论",
            "旧页面提供的错误记录",
            "未通过的完整报告",
        ] {
            assert!(!input.prompt().contains(text));
            assert!(!read("index.md").contains(text));
        }
        drop(snapshot);
        fs::remove_dir(root).unwrap();
    }
}

#[test]
#[ignore = "requires a configured ADX sandbox and a mountable LAB_STATE_DIR"]
fn adx_archive_is_read_only() -> SdkResult<()> {
    let root = PathBuf::from(env::var("LAB_STATE_DIR")?).join(Uuid::new_v4().to_string());
    fs::create_dir(&root)?;
    let mut input: Input = serde_json::from_value(json!({
        "researcher":{"adapter":"codex","name":"A","model":""},
        "seed":42,"seat":0,"parent":"base","prior":"base","leader":"base"
    }))?;
    input
        .archive
        .push(Entry::from(&json!({"note":"check archive"})));
    let archive = Snapshot::create(&root, &input, |_| Ok("test".into()))?;
    let adx = managed_agents_sdk::Adx::from_env()?;
    let config = WorkspaceSpec {
        cwd: "/archive".into(),
        mounts: vec![archive.mount()],
    };
    let sandbox = adx.create(&env::var("ACP_IMAGE")?, &config, 120, 300)?;
    let result=adx.exec(&sandbox,"/archive","grep -q round-1.md index.md && grep -q check round-1.md && test -r leader.mjs && ! touch write-test",&json!({}));
    adx.release(&sandbox)?;
    drop(archive);
    fs::remove_dir(root)?;
    assert_eq!(result?["exit_code"], 0);
    Ok(())
}
