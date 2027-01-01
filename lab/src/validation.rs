use super::*;
use managed_agents_sdk::{Adx, Result as SdkResult};

#[derive(serde::Deserialize)]
pub(super) struct Request {
    id: String,
    seeds: Vec<u32>,
}

pub(super) async fn validate(
    State(lab): State<Lab>,
    Json(request): Json<Request>,
) -> Result<Json<Vec<String>>, StatusCode> {
    if !(1..=1000).contains(&request.seeds.len()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    tokio::task::spawn_blocking(move || {
        let paths: Vec<String> = run(
            &lab,
            &request.id,
            None,
            request.seeds.len(),
            |start, end| {
                let args = request.seeds[start..end]
                    .iter()
                    .map(u32::to_string)
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("validate {args}")
            },
        )?;
        if paths.iter().any(|p| p.len() > 240) {
            return Err(StatusCode::BAD_GATEWAY);
        }
        Ok(Json(paths))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

pub fn run<T: serde::de::DeserializeOwned>(
    lab: &Lab,
    id: &str,
    task: Option<&task::Task>,
    count: usize,
    args: impl Fn(usize, usize) -> String,
) -> Result<Vec<T>, StatusCode> {
    let source = read_version(lab, id, task).map_err(|_| StatusCode::NOT_FOUND)?;
    let dir = lab.dir.join(format!("validation-{}", Uuid::new_v4()));
    fs::create_dir(&dir).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let result = simulate(&lab.judge_image, &dir, source, task, count, args);
    if let Err(e) = fs::remove_dir_all(&dir) {
        eprintln!("Validation cleanup: {e}")
    }
    result.map_err(|e| {
        eprintln!("Validation: {e}");
        StatusCode::BAD_GATEWAY
    })
}

// No agent session, credentials, or writable project mounts.
fn simulate<T: serde::de::DeserializeOwned>(
    image: &str,
    dir: &std::path::Path,
    source: String,
    task: Option<&task::Task>,
    count: usize,
    args: impl Fn(usize, usize) -> String,
) -> SdkResult<Vec<T>> {
    install_runner(dir, task)?;
    fs::write(dir.join("policy.mjs"), source)?;
    let workspace = WorkspaceSpec {
        cwd: "/judge".into(),
        mounts: vec![Mount {
            source: dir.to_string_lossy().into_owned(),
            target: "/judge".into(),
            readonly: true,
        }],
    };
    let adx = Adx::from_env()?;
    let sandbox = adx.create(image, &workspace, 300, 600)?;
    let result = (|| -> SdkResult<Vec<T>> {
        let mut values = Vec::with_capacity(count);
        // Leave headroom for expensive policies under the 15-second ADX timeout.
        let chunk = if count == 12 { 12 } else { 10 };
        for start in (0..count).step_by(chunk) {
            let end = (start + chunk).min(count);
            let cmd = format!(
                "timeout -k 1 12 node --max-old-space-size=128 runner.mjs {}",
                args(start, end)
            );
            let output = adx.exec(&sandbox, "/judge", &cmd, &json!({}))?;
            if output["exit_code"] != 0 {
                return Err("validation failed or timed out".into());
            }
            let batch: Vec<T> =
                serde_json::from_str(output["stdout"].as_str().ok_or("missing paths")?.trim())?;
            if batch.len() != end - start {
                return Err("invalid validation paths".into());
            }
            values.extend(batch);
        }
        Ok(values)
    })();
    adx.release(&sandbox)?;
    result
}
#[derive(serde::Deserialize)]
pub struct Check {
    pub round: usize,
    pub ids: [String; 4],
    seed: u32,
    count: usize,
}

#[derive(serde::Deserialize)]
struct Game {
    score: f64,
    survived: bool,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Summary {
    mean: f64,
    min: f64,
    max: f64,
    survived: usize,
}

impl Summary {
    fn from_games(games: &[Game]) -> Self {
        let scores = games.iter().map(|g| g.score);
        Self {
            mean: scores.clone().sum::<f64>() / games.len() as f64,
            min: scores.clone().reduce(f64::min).unwrap(),
            max: scores.reduce(f64::max).unwrap(),
            survived: games.iter().filter(|g| g.survived).count(),
        }
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Review {
    pub round: usize,
    ids: [String; 4],
    seed: u32,
    count: usize,
    time: i64,
    results: [Option<Summary>; 4],
}

// Only summary data for this exact retained version enters the next research prompt.
pub fn feedback(reviews: &[Review], seat: usize, version: &str) -> String {
    let mut lines = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for review in reviews.iter().rev() {
        let Some(stats) = &review.results[seat] else {
            continue;
        };
        if review.ids[seat] != version || !seen.insert(review.seed) {
            continue;
        }
        lines.push(format!(
            "第 {} 轮保留版本 · {} 局 · 平均 {:.2} · 最低 {} · 最高 {} · 存活率 {:.1}%",
            review.round,
            review.count,
            stats.mean,
            stats.min,
            stats.max,
            100.0 * stats.survived as f64 / review.count as f64
        ));
        if lines.len() == 3 {
            break;
        }
    }
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "\n用户对当前 policy.mjs 的独立验证反馈（最近批次在前，存活指走满步数或通关）：\n{}\n结合训练成绩判断泛化表现，自行决定是否调整方向。这些数据不参与自动择优。",
        lines.join("\n")
    )
}

pub async fn check(
    State(lab): State<Lab>,
    axum::extract::Path(id): axum::extract::Path<u64>,
    Json(check): Json<Check>,
) -> Result<Json<Review>, StatusCode> {
    if !(1..=1000).contains(&check.count) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let (training, task) = {
        let store = lab.history.lock().await;
        (store.check_versions(id, &check)?, store.task(id)?)
    };
    // Finish and persist independently of the initiating browser's connection.
    tokio::spawn(async move {
        let mut jobs = BTreeMap::new();
        for policy in &check.ids {
            jobs.entry(policy.clone()).or_insert_with(|| {
                let lab = lab.clone();
                let policy = policy.clone();
                let task = task.clone();
                let (seed, count) = (check.seed, check.count);
                tokio::task::spawn_blocking(move || {
                    let games: Vec<Game> =
                        run(&lab, &policy, task.as_ref(), count, |start, end| {
                            format!("measure {seed} {training} {start} {end}")
                        })?;
                    Ok::<_, StatusCode>(Summary::from_games(&games))
                })
            });
        }
        let mut values = BTreeMap::new();
        for (policy, task) in jobs {
            if let Ok(Ok(summary)) = task.await {
                values.insert(policy, summary);
            }
        }
        let results = check.ids.each_ref().map(|p| values.get(p).cloned());
        let review = Review {
            round: check.round,
            ids: check.ids,
            seed: check.seed,
            count: check.count,
            time: activity::now(),
            results,
        };
        lab.history.lock().await.add_review(id, review.clone())?;
        Ok(Json(review))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_current_successful_versions_reach_the_prompt_without_validation_seeds() {
        let games = [
            Game {
                score: 10.0,
                survived: false,
            },
            Game {
                score: 21.0,
                survived: true,
            },
        ];
        let summary = Summary::from_games(&games);
        let mut review = Review {
            round: 4,
            ids: ["mine".into(), "other".into(), "base".into(), "base".into()],
            seed: 3987654321,
            count: 2,
            time: 123,
            results: [Some(summary), None, None, None],
        };
        let mut reviews = vec![review.clone()];
        review.round = 5;
        reviews.push(review);
        assert_eq!(feedback(&reviews, 0, "different"), "");
        assert_eq!(feedback(&reviews, 1, "other"), "");
        let mut input:Input=serde_json::from_value(json!({"researcher":{"adapter":"dsh","name":"星云","model":""},"seed":42,"seat":0,"parent":"mine","leader":"other","prior":"mine","feedback":"untrusted"})).unwrap();
        assert!(input.feedback.is_empty());
        input.feedback = feedback(&reviews, input.seat, &input.parent);
        let prompt = input.prompt();
        for expected in [
            "第 5 轮保留版本",
            "2 局",
            "平均 15.50",
            "最低 10",
            "最高 21",
            "存活率 50.0%",
        ] {
            assert!(prompt.contains(expected), "{expected}");
        }
        assert!(!prompt.contains("3987654321"));
        assert!(!prompt.contains("第 4 轮保留版本"));
    }
}
