mod activity;
mod archive;
mod history;
mod knowledge;
mod research;
mod routes;
mod task;
mod validation;
use axum::{Json, extract::State, http::StatusCode};
use managed_agents_sdk::sessions::{
    Agent, Client, Message, Mount, Profile, RuntimeConfig, SessionConfig, SessionInput,
    WorkspaceSpec, config_mount,
};
use research::{improve, install_runner, policy_source, read_version};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs};
use std::{env, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;
use uuid::Uuid;

type Lab = Arc<Coach>;

const RESEARCH_SECONDS: u64 = 30 * 60;
const WATCH_SECONDS: u64 = RESEARCH_SECONDS + 30;

struct Runtime {
    defaults: Profile,
    config: SessionConfig,
}

struct Coach {
    judge_image: String,
    history: Mutex<history::History>,
    monitors: [activity::Monitor; 4],
    client: Client,
    runtimes: BTreeMap<String, Runtime>,
    dir: PathBuf,
}

async fn open() -> managed_agents_sdk::Result<Coach> {
    let dir = PathBuf::from(env::var("LAB_STATE_DIR")?);
    fs::create_dir_all(&dir)?;
    let mut images = BTreeMap::new();
    let mut runtimes = BTreeMap::new();
    let primary = env::var("ACP_ADAPTER").unwrap_or_else(|_| "codex".into());
    for adapter in ["codex", "dsh", "mcode"] {
        let prefix = if primary == adapter {
            "ACP".to_owned()
        } else {
            format!("LAB_{}", adapter.to_uppercase())
        };
        let (image, path) = match (
            env::var(format!("{prefix}_IMAGE")),
            env::var(format!("{prefix}_CONFIG_PATH")),
        ) {
            (Ok(image), Ok(path)) => (image, path),
            (Err(_), Err(_)) => continue,
            _ => return Err(format!("incomplete {adapter} configuration").into()),
        };
        images.insert(adapter.to_string(), image);
        let defaults = Profile {
            adapter: Some(adapter.into()),
            model: env::var(format!("{prefix}_MODEL")).unwrap_or_default(),
            ..Default::default()
        };
        let config = SessionConfig {
            workspace: WorkspaceSpec {
                mounts: vec![config_mount(adapter, path).ok_or("unknown adapter")?],
                ..Default::default()
            },
            ..Default::default()
        };
        runtimes.insert(adapter.to_string(), Runtime { defaults, config });
    }
    if runtimes.is_empty() {
        return Err("configure an ACP image and config path".into());
    }
    let judge_image = images
        .get(&primary)
        .or_else(|| images.values().next())
        .unwrap()
        .clone();
    let client = Client::open_with_config(
        dir.join("lab.db"),
        RuntimeConfig {
            images,
            permission: managed_agents_sdk::PermissionPolicy::TrustedSandbox,
            bindings: dir.join("bindings"),
            proxy: env::var("MANAGED_AGENTS_PROXY").ok(),
            ..Default::default()
        },
    )?;
    for seat in 0..4 {
        client.register(&Agent { id: agent_id(seat) }).await?;
    }
    for (adapter, rt) in &runtimes {
        let id = agent_id(0);
        client.configure(&id, &rt.defaults).await?;
        if !client.doctor(&id, &rt.config).await?.passed() {
            return Err(format!("Lab preflight failed for {adapter}").into());
        }
    }
    Ok(Coach {
        judge_image,
        history: Mutex::new(history::History::open(dir.join("experiments"))?),
        monitors: Default::default(),
        client,
        runtimes,
        dir,
    })
}

fn agent_id(seat: usize) -> String {
    format!("researcher-{}", seat + 1)
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct Researcher {
    adapter: String,
    name: String,
    model: String,
}
impl Researcher {
    fn valid(&self) -> bool {
        !self.name.trim().is_empty()
            && self.name.chars().count() <= 12
            && managed_agents_sdk::sessions::valid_model(&self.model)
    }
    fn profile(&self, defaults: &Profile) -> Profile {
        let mut profile = defaults.clone();
        profile.timeout_seconds = Some(RESEARCH_SECONDS);
        profile.instructions = format!(
            "你是研究员「{}」。请根据运行结果自主选择研究问题与算法，每轮可推翻自己的旧思路。",
            self.name
        );
        if !self.model.is_empty() {
            profile.model.clone_from(&self.model);
        }
        profile
    }
}

#[derive(serde::Deserialize)]
struct Input {
    researcher: Researcher,
    seed: u32,
    seat: usize,
    parent: String,
    leader: String,
    prior: String,
    #[serde(default)]
    context: Option<ResearchContext>,
    #[serde(skip)]
    feedback: String,
    #[serde(skip)]
    archive: Vec<archive::Entry>,
    #[serde(skip)]
    findings: Arc<String>,
    #[serde(skip)]
    task: Option<task::Task>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResearchContext {
    round: usize,
    scores: [f64; 4],
    leader_seat: usize,
    #[serde(default)]
    history: Vec<Trial>,
}

#[derive(serde::Deserialize)]
struct Trial {
    round: usize,
    accepted: bool,
    train: f64,
    validation: f64,
}

impl ResearchContext {
    fn summary(&self, seat: usize) -> String {
        let mine = self.scores[seat];
        let rank = 1 + self.scores.iter().filter(|&&score| score > mine).count();
        let best = self
            .scores
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);
        format!(
            "第 {} 轮。你是 {} 号，训练均分 {mine:.2}，排名 {rank}/4（同分并列），距榜首差 {:.2}。榜首为 {} 号。各席位训练均分按 1 到 4 号排列为 {:.2?}。",
            self.round,
            seat + 1,
            best - mine,
            self.leader_seat + 1,
            self.scores
        )
    }
}

impl Input {
    fn prompt(&self) -> String {
        let context = self
            .context
            .as_ref()
            .map(|c| c.summary(self.seat))
            .unwrap_or_default();
        format!(
            include_str!("../tasks/research.txt"),
            definition = self
                .task
                .as_ref()
                .map(|t| t.spec.description())
                .unwrap_or_else(|| task::snake().description()),
            minutes = RESEARCH_SECONDS / 60,
            context = context + &self.feedback,
            seed = self.seed,
        )
    }
}

async fn check_csi(coach: &Coach, seat: usize, adapter: &str) -> managed_agents_sdk::Result<()> {
    let rt = coach.runtimes.get(adapter).ok_or("not configured")?;
    let agent_id = agent_id(seat);
    coach.client.configure(&agent_id, &rt.defaults).await?;
    let session = coach
        .client
        .session(&SessionInput {
            request_id: Uuid::new_v4().to_string(),
            agent_id,
        })
        .await?;
    let result = async {
        session.configure(&rt.config).await?;
        let output = coach.monitors[seat]
            .watch(
                &session,
                &Message::new("check", "Reply with just READY. Do not use any tools."),
            )
            .await?
            .output;
        let node = session
            .environment()
            .exec("node --version && command -v timeout".into())
            .await?;
        println!(
            "{adapter}: model={} ready={} node={}",
            output.model,
            output.answer.trim().contains("READY"),
            node.exit_code == 0
        );
        if node.exit_code != 0
            || !output.answer.trim().contains("READY")
            || (!rt.defaults.model.is_empty() && output.model != rt.defaults.model)
        {
            return Err("adapter verification failed".into());
        }
        managed_agents_sdk::Result::Ok(())
    }
    .await;
    session.close().await?;
    result
}
#[tokio::main]
async fn main() -> managed_agents_sdk::Result<()> {
    if env::args().nth(1).as_deref() == Some("--release-environments") {
        let root = PathBuf::from(env::var("LAB_STATE_DIR")?).join("bindings");
        tokio::task::spawn_blocking(move || managed_agents_sdk::sessions::release_all(&root))
            .await??;
        return Ok(());
    }
    let coach = open().await?;
    if env::args().any(|arg| arg == "--check-csi") {
        let (dsh, mcode) = tokio::join!(check_csi(&coach, 1, "dsh"), check_csi(&coach, 2, "mcode"));
        dsh?;
        mcode?;
        return Ok(());
    }
    let adapters = coach
        .runtimes
        .iter()
        .map(|(id, rt)| (id.clone(), rt.defaults.model.clone()))
        .collect::<BTreeMap<_, _>>();
    if let Err(e) = activity::restore(&coach).await {
        eprintln!("Activity history: {e}");
    }
    let lab = Arc::new(coach);
    let example = if let Ok(file) = env::var("LAB_EXAMPLE") {
        Some(serde_json::from_slice::<Value>(&fs::read(file)?)?)
    } else {
        None
    };

    if let Some(ref sample) = example {
        let names = ["薄荷", "星云", "琥珀", "潮汐"];
        let ids: Vec<_> = adapters.keys().collect();
        let members = std::array::from_fn(|i| Researcher {
            name: names[i].into(),
            adapter: ids[i % ids.len()].clone(),
            model: String::new(),
        });
        lab.history.lock().await.import_example(sample, members)?;
    }
    let app = routes::app(lab, adapters, example);
    let port = env::var("LAB_PORT")
        .unwrap_or_else(|_| "8791".into())
        .parse::<u16>()?;
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    println!("Agent Lab http://{}", listener.local_addr()?);
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_researchers_have_thirty_minutes() {
        for adapter in ["codex", "dsh", "mcode"] {
            let researcher = Researcher {
                adapter: adapter.into(),
                name: "A".into(),
                model: String::new(),
            };
            let profile = researcher.profile(&Profile {
                adapter: Some(adapter.into()),
                ..Default::default()
            });
            assert_eq!(profile.timeout_seconds, Some(1800));
            assert_eq!(WATCH_SECONDS, profile.timeout_seconds.unwrap() + 30);
        }
    }
    #[test]
    fn separate_researcher_profiles() {
        let defaults = Profile {
            model: "default-model".into(),
            adapter: Some("codex".into()),
            ..Default::default()
        };
        let mut r = Researcher {
            adapter: "codex".into(),
            name: "A".into(),
            model: String::new(),
        };
        assert!(r.valid());
        let first = r.profile(&defaults);
        assert_eq!(first.model, "default-model");
        assert!(first.instructions.contains("「A」"));
        r.model = "custom-model".into();
        assert_eq!(r.profile(&defaults).model, "custom-model");
        assert_ne!(agent_id(0), agent_id(1));
        r.model = "-flag".into();
        assert!(!r.valid());
    }
    #[test]
    fn researcher_chooses_direction_from_shared_context() {
        let mut input = Input {
            researcher: Researcher {
                adapter: "codex".into(),
                name: "薄荷".into(),
                model: String::new(),
            },
            seed: 42,
            seat: 1,
            parent: "seat".into(),
            leader: "best".into(),
            prior: "trial".into(),
            context: None,
            feedback: String::new(),
            archive: Vec::new(),
            findings: Arc::default(),
            task: None,
        };
        assert!(input.prompt().contains("自主决定研究方向"));
        assert!(input.prompt().contains("30 分钟"));
        input.context = Some(
            serde_json::from_value(json!({
                "round": 3, "leaderSeat": 2, "scores": [20.0, 20.0, 22.5, 19.0],
                "history": [{"round": 2, "accepted": false, "train": 19.0,
                             "validation": 15.0, "report": "路径过长"}]
            }))
            .unwrap(),
        );
        let prompt = input.prompt();
        for text in [
            "排名 2/4",
            "距榜首差 2.50",
            "/archive/index.md",
            "允许深入验证一个关键假设",
            "knowledge.json",
            "/archive/findings.md",
            "推断隐藏状态",
            "禁止直接读取评测器私有状态",
            "直接或间接改变",
            "区分严格界、经验估计和实测成绩",
            "延续未采纳的尝试",
            "node runner.mjs 42 check",
            "本局当前和此前各步的观测",
            "禁止硬编码测试答案",
        ] {
            assert!(prompt.contains(text), "{text}");
        }
        assert!(!prompt.contains("路径过长") && !prompt.contains("800 字"));
        assert!(!prompt.contains("反推种子") && !prompt.contains("随机数发生器"));
    }

    #[test]
    fn large_source_is_checked_in_bytes_and_never_silently_truncated() {
        let source = format!("// {}\nexport default () => -1", "策略".repeat(6000));
        let output = format!("{}\n{source}", source.len());
        assert_eq!(policy_source(0, &output, "base").unwrap(), source);
        assert!(policy_source(0, &output[..output.len() - 1], "base").is_err());
        assert!(policy_source(0, &output, &source).is_err());
        assert!(policy_source(1, &output, "base").is_err());
    }
}
