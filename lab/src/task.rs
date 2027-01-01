use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Spec {
    pub name: String,
    pub goal: String,
    pub rules: String,
    pub scoring: String,
    #[serde(default)]
    pub engine: String,
    #[serde(default)]
    pub policy: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Task {
    pub spec: Spec,
    pub initial: Vec<String>,
}

pub fn snake() -> Spec {
    Spec {
        name: "贪吃蛇".into(),
        goal: "在未见局面也能稳定多吃果实。".into(),
        rules: "12×12 棋盘，行优先编号 0..143。默认导出同步函数 (body, food) => 下一格编号，body 从头到尾，尾巴可进入，无路返回 -1。每局最多 240 步，连续 48 步未吃则结束。策略只能依据本局当前和此前各步的观测决策。".into(),
        scoring: "每吃到一枚果实得 1 分，按每局果实数计分。走满 240 步或通关视为存活。".into(),
        engine: include_str!("../tasks/snake/engine.mjs").into(),
        policy: include_str!("../tasks/snake/policy.mjs").into(),
    }
}

impl Spec {
    pub fn valid(&self) -> bool {
        [&self.name, &self.goal, &self.rules, &self.scoring]
            .iter()
            .all(|s| !s.trim().is_empty())
    }
    pub fn description(&self) -> String {
        format!(
            "实验名称：{}\n研究任务：{}\n实验规则：{}\n评分方式：{}",
            self.name, self.goal, self.rules, self.scoring
        )
    }
}

#[derive(Deserialize)]
pub struct Draft {
    spec: Spec,
    seed: u32,
    researcher: Option<Researcher>,
}
type Failure = (StatusCode, String);

async fn generate(
    lab: &Lab,
    form: &Draft,
    author: &Researcher,
) -> managed_agents_sdk::Result<Spec> {
    let runtime = lab.runtimes.get(&author.adapter).ok_or("执行器不可用")?;
    let id = Uuid::new_v4().to_string();
    let work = lab.dir.join(&id).join("work");
    fs::create_dir_all(&work)?;
    install_runner(&work, None)?;
    for (name, source) in [
        ("engine.mjs", &form.spec.engine),
        ("policy.mjs", &form.spec.policy),
    ] {
        fs::write(work.join(name), source)?;
    }
    let mut config = runtime.config.clone();
    config.workspace.cwd = "/work".into();
    config.workspace.mounts.push(Mount {
        source: work.to_string_lossy().into_owned(),
        target: "/work".into(),
        readonly: false,
    });
    let agent_id = format!("designer-{id}");
    lab.client
        .register(&Agent {
            id: agent_id.clone(),
        })
        .await?;
    let mut profile = author.profile(&runtime.defaults);
    profile.instructions = "你是实验设计员，负责实现用户指定的可复现评测和简单起点策略。".into();
    lab.client.configure(&agent_id, &profile).await?;
    let session = lab
        .client
        .session(&SessionInput {
            request_id: id,
            agent_id,
        })
        .await?;
    let result = async {
        session.configure(&config).await?;
        let description = form.spec.description();
        let seed = form.seed;
        let msg = Message::new(
            "design",
            format!(
                include_str!("../tasks/design.txt"),
                description = description,
                seed = seed
            ),
        );
        session.send(&msg).await?;
        let mut spec = form.spec.clone();
        for (file, field) in [
            ("engine.mjs", &mut spec.engine),
            ("policy.mjs", &mut spec.policy),
        ] {
            let output = session
                .environment()
                .exec_full(format!(
                    "test -f {file} && test ! -L {file} && wc -c < {file} && cat {file}"
                ))
                .await?;
            *field = policy_source(output.exit_code, &output.stdout, "")?.into();
        }
        Ok(spec)
    }
    .await;
    session.close().await?;
    result
}

pub async fn design(
    State(lab): State<Lab>,
    Json(form): Json<Draft>,
) -> Result<Json<Spec>, Failure> {
    let author = form
        .researcher
        .as_ref()
        .filter(|r| r.valid() && lab.runtimes.contains_key(&r.adapter))
        .ok_or((StatusCode::BAD_REQUEST, "请选择有效的研究员".into()))?;
    if !form.spec.valid() || form.seed > 999999 {
        return Err((StatusCode::BAD_REQUEST, "请补全实验定义".into()));
    }
    let author = author.clone();
    tokio::spawn(async move { generate(&lab, &form, &author).await })
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "生成任务中断".into()))?
        .map(Json)
        .map_err(|e| {
            eprintln!("Design: {e}");
            (
                StatusCode::BAD_GATEWAY,
                "研究员未能生成两个有效文件，请检查任务要求后重试。".into(),
            )
        })
}

pub async fn prepare(lab: Lab, spec: Spec, seed: u32) -> Result<Task, StatusCode> {
    if !spec.valid()
        || spec.engine.trim().is_empty()
        || spec.policy.trim().is_empty()
        || seed > 999999
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    tokio::task::spawn_blocking(move || {
        let mut task = Task {
            spec,
            initial: vec![],
        };
        let scores: Vec<String> = validation::run(&lab, "base", Some(&task), 12, |_, _| {
            format!("{seed} judge")
        })?;
        validate_scores(&scores)?;
        task.initial = scores;
        Ok(task)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}
pub fn validate_scores(scores: &[String]) -> Result<(), StatusCode> {
    if scores.len() != 12
        || scores
            .iter()
            .any(|s| serde_json::from_str::<f64>(s).is_err())
    {
        return Err(StatusCode::BAD_GATEWAY);
    }
    Ok(())
}
pub async fn preview(
    State(lab): State<Lab>,
    Json(form): Json<Draft>,
) -> Result<Json<Task>, StatusCode> {
    prepare(lab, form.spec, form.seed).await.map(Json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_definitions_control_the_prompt_and_starting_strategy() {
        let mut input:Input=serde_json::from_value(json!({"researcher":{"adapter":"codex","model":"","name":"A"},"seed":42,"seat":0,"parent":"base","leader":"base","prior":"base"})).unwrap();
        let mut spec = snake();
        assert!(input.prompt().contains(&spec.rules));
        spec.name = "仓库配送".into();
        spec.goal = "减少总费用".into();
        spec.rules = "从给定仓库中选择一个编号".into();
        spec.scoring = "分数为负运费".into();
        spec.engine = "export function play(){}".into();
        spec.policy = "export default ()=>0".into();
        input.task = Some(Task {
            spec: spec.clone(),
            initial: vec!["-1.25".into(); 12],
        });
        let prompt = input.prompt();
        assert!(prompt.contains(&spec.description()));
        assert!(!prompt.contains("蛇身"));
        let dir = env::temp_dir().join(Uuid::new_v4().to_string());
        fs::create_dir(&dir).unwrap();
        install_runner(&dir, input.task.as_ref()).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("task.mjs")).unwrap(),
            spec.engine
        );
        fs::remove_dir_all(dir).unwrap();
        assert!(validate_scores(&vec!["-1.25".to_string(); 12]).is_ok());
        assert!(validate_scores(&vec!["NaN".to_string(); 12]).is_err());
    }
}
