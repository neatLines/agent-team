use super::*;
use axum::extract::Path;
use serde::{Deserialize, Serialize};

type Batch = [Value; 4];
type Api<T> = Result<T, StatusCode>;

#[derive(Clone, Serialize, Deserialize)]
pub struct Experiment {
    id: u64,
    revision: u64,
    seed: u32,
    limit: usize,
    members: [Researcher; 4],
    #[serde(default)]
    task: Option<task::Task>,
    // Candidates keep the judge's paths. Scores are derived by the same replay as live results.
    rounds: Vec<Batch>,
    pending: Option<Batch>,
    #[serde(default)]
    reviews: Vec<validation::Review>,
}

impl Experiment {
    fn finish(&mut self) {
        if let Some(mut batch) = self.pending.take() {
            for slot in &mut batch {
                if slot.is_null() {
                    *slot = json!({"error":"服务中断，未收到候选"});
                }
            }
            self.rounds.push(batch);
            self.revision += 1;
        }
    }
}

pub struct History {
    dir: PathBuf,
    records: BTreeMap<u64, Experiment>,
}

impl History {
    pub fn open(dir: PathBuf) -> std::io::Result<Self> {
        fs::create_dir_all(&dir)?;
        let mut history = Self {
            dir,
            records: BTreeMap::new(),
        };
        for entry in fs::read_dir(&history.dir)? {
            let path = entry?.path();
            if path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let mut item: Experiment = serde_json::from_slice(&fs::read(path)?)?;
            if item.pending.is_some() {
                item.finish();
                history.write(&item)?;
            }
            history.records.insert(item.id, item);
        }
        Ok(history)
    }

    fn write(&self, item: &Experiment) -> std::io::Result<()> {
        let tmp = self.dir.join(format!("{}.tmp", item.id));
        let mut file = fs::File::create(&tmp)?;
        use std::io::Write;
        file.write_all(&serde_json::to_vec(item)?)?;
        file.sync_all()?;
        fs::rename(tmp, self.dir.join(format!("{}.json", item.id)))?;
        fs::File::open(&self.dir)?.sync_all()
    }

    fn save(&mut self, item: Experiment) -> Api<()> {
        self.write(&item).map_err(|e| {
            eprintln!("Lab history: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
        self.records.insert(item.id, item);
        Ok(())
    }

    fn editable(&self, id: u64, revision: u64) -> Api<Experiment> {
        let item = self.records.get(&id).ok_or(StatusCode::NOT_FOUND)?;
        if item.pending.is_some() || item.revision != revision {
            return Err(StatusCode::CONFLICT);
        }
        Ok(item.clone())
    }

    pub fn import_example(
        &mut self,
        example: &Value,
        members: [Researcher; 4],
    ) -> std::io::Result<()> {
        if !self.records.is_empty() {
            return Ok(());
        }
        let seed = example["seed"]
            .as_u64()
            .filter(|v| *v <= 999999)
            .ok_or(std::io::ErrorKind::InvalidData)? as u32;
        let mut batch: Batch = std::array::from_fn(|_| json!({"error":"示例未提供该席位的报告"}));
        batch[0] = example.clone();
        let record = Experiment {
            id: 1,
            revision: 1,
            seed,
            limit: 0,
            members,
            task: None,
            rounds: vec![batch],
            pending: None,
            reviews: vec![],
        };
        self.write(&record)?;
        self.records.insert(1, record);
        Ok(())
    }

    pub fn task(&self, id: u64) -> Api<Option<task::Task>> {
        Ok(self
            .records
            .get(&id)
            .ok_or(StatusCode::NOT_FOUND)?
            .task
            .clone())
    }
    pub fn check_versions(&self, id: u64, check: &validation::Check) -> Api<u32> {
        let item = self.records.get(&id).ok_or(StatusCode::NOT_FOUND)?;
        if check.round > item.rounds.len() {
            return Err(StatusCode::BAD_REQUEST);
        }
        for (seat, policy) in check.ids.iter().enumerate() {
            if policy != "base"
                && !item.rounds[..check.round]
                    .iter()
                    .any(|batch| batch[seat]["id"].as_str() == Some(policy))
            {
                return Err(StatusCode::BAD_REQUEST);
            }
        }
        Ok(item.seed)
    }
    pub fn add_review(&mut self, id: u64, review: validation::Review) -> Api<()> {
        // Read the latest snapshot under the same lock used by research deliveries.
        // Feedback doesn't invalidate a running round or change selection.
        let mut record = self.records.get(&id).ok_or(StatusCode::NOT_FOUND)?.clone();
        record.reviews.push(review);
        self.save(record)
    }
    pub fn list(&self) -> Value {
        Value::Array(self.records.values().map(|r|json!({
            "id":r.id,"name":r.task.as_ref().map_or("贪吃蛇",|t|t.spec.name.as_str()),"seed":r.seed,"revision":r.revision,"rounds":r.rounds.len(),
            "pending":r.pending.as_ref().map_or(0,|b| b.iter().filter(|v|v.is_null()).count())
        })).collect())
    }
    fn record(&mut self, id: u64, seat: usize, candidate: Value) -> Api<()> {
        let mut item = self.records.get(&id).ok_or(StatusCode::NOT_FOUND)?.clone();
        let batch = item.pending.as_mut().ok_or(StatusCode::CONFLICT)?;
        batch[seat] = candidate;
        if batch.iter().all(|v| !v.is_null()) {
            item.finish()
        }
        self.save(item)
    }
}

#[derive(Deserialize)]
pub struct Settings {
    seed: u32,
    limit: usize,
    members: [Researcher; 4],
    #[serde(default)]
    revision: u64,
    fork: Option<(u64, usize)>,
    spec: Option<task::Spec>,
}
impl Settings {
    fn check(&self, lab: &Lab) -> Api<()> {
        if self.seed > 999999
            || self
                .members
                .iter()
                .any(|m| !m.valid() || !lab.runtimes.contains_key(&m.adapter))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        Ok(())
    }
}
pub async fn create(State(lab): State<Lab>, Json(data): Json<Settings>) -> Api<Json<Experiment>> {
    data.check(&lab)?;
    let mut task = match data.spec {
        Some(spec) if data.fork.is_none() && spec != task::snake() => {
            Some(task::prepare(lab.clone(), spec, data.seed).await?)
        }
        _ => None,
    };
    let mut store = lab.history.lock().await;
    let (rounds, reviews) = if let Some((parent, at)) = data.fork {
        let src = store.records.get(&parent).ok_or(StatusCode::NOT_FOUND)?;
        task = src.task.clone();
        if src.seed != data.seed || at > src.rounds.len() {
            return Err(StatusCode::BAD_REQUEST);
        }
        (
            src.rounds[..at].to_vec(),
            src.reviews
                .iter()
                .filter(|r| r.round <= at)
                .cloned()
                .collect(),
        )
    } else {
        (vec![], vec![])
    };
    let id = store
        .records
        .keys()
        .next_back()
        .copied()
        .unwrap_or_default()
        + 1;
    let item = Experiment {
        id,
        revision: 1,
        seed: data.seed,
        members: data.members,
        task,
        limit: data.limit,
        rounds,
        reviews,
        pending: None,
    };
    store.save(item.clone())?;
    Ok(Json(item))
}
pub async fn update(
    State(lab): State<Lab>,
    Path(id): Path<u64>,
    Json(data): Json<Settings>,
) -> Api<Json<Experiment>> {
    data.check(&lab)?;
    let mut store = lab.history.lock().await;
    let mut item = store.editable(id, data.revision)?;
    item.members = data.members;
    item.limit = data.limit;
    item.revision += 1;
    store.save(item.clone())?;
    Ok(Json(item))
}
pub async fn get_record(State(lab): State<Lab>, Path(id): Path<u64>) -> Api<Json<Experiment>> {
    lab.history
        .lock()
        .await
        .records
        .get(&id)
        .cloned()
        .map(Json)
        .ok_or(StatusCode::NOT_FOUND)
}

pub async fn reviews(
    State(lab): State<Lab>,
    Path(id): Path<u64>,
) -> Api<Json<Vec<validation::Review>>> {
    let store = lab.history.lock().await;
    Ok(Json(
        store
            .records
            .get(&id)
            .ok_or(StatusCode::NOT_FOUND)?
            .reviews
            .clone(),
    ))
}

#[derive(Deserialize)]
pub struct Submission {
    revision: u64,
    inputs: [Input; 4],
}

// Reserve the whole round before any model request. Client disconnects do not cancel it.
pub async fn start(
    State(lab): State<Lab>,
    Path(id): Path<u64>,
    Json(data): Json<Submission>,
) -> Api<StatusCode> {
    let mut store = lab.history.lock().await;
    if store.records.values().any(|r| r.pending.is_some()) {
        return Err(StatusCode::CONFLICT);
    }
    let mut item = store.editable(id, data.revision)?;
    if item.limit > 0 && item.rounds.len() >= item.limit {
        return Err(StatusCode::CONFLICT);
    }
    for (i, input) in data.inputs.iter().enumerate() {
        if [&input.parent, &input.leader, &input.prior]
            .into_iter()
            .any(|id| {
                id != "base"
                    && !item
                        .rounds
                        .iter()
                        .flatten()
                        .any(|v| v["id"].as_str() == Some(id.as_str()))
            })
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        if input.seat != i
            || input.seed != item.seed
            || input.researcher != item.members[i]
            || input
                .context
                .as_ref()
                .is_none_or(|c| c.leader_seat >= 4 || c.round != item.rounds.len() + 1)
        {
            return Err(StatusCode::BAD_REQUEST);
        }
    }
    let mut inputs = data.inputs;
    let findings = Arc::new(knowledge::digest(&item.rounds));
    for input in &mut inputs {
        input.findings = findings.clone();
        input.archive = item
            .rounds
            .iter()
            .map(|batch| archive::Entry::from(&batch[input.seat]))
            .collect();
        input.task = item.task.clone();
        input.feedback = validation::feedback(&item.reviews, input.seat, &input.parent);
        if item.task.is_some() {
            input.feedback = input
                .feedback
                .replace("存活指走满步数或通关", "达标条件见评分方式")
                .replace("存活率", "达标率");
        }
    }
    item.pending = Some(Default::default());
    store.save(item)?;
    for input in inputs {
        let lab = lab.clone();
        tokio::spawn(async move {
            let seat = input.seat;
            let monitor = &lab.monitors[seat];
            monitor.begin(&input.researcher.name, &input.researcher.adapter);
            let worker = lab.clone();
            let result = tokio::spawn(async move { improve(&worker, input).await }).await;
            let value = match result {
                Ok(Ok(v)) => v,
                error => {
                    eprintln!("Lab research failed: {error:?}");
                    json!({"error":"未交付有效策略或研究发现"})
                }
            };
            let message = completion(&value);
            let saved = lab.history.lock().await.record(id, seat, value);
            monitor.finish(message.filter(|_| saved.is_ok()));
        });
    }
    Ok(StatusCode::ACCEPTED)
}

fn completion(value: &Value) -> Option<&'static str> {
    match (value.get("paths"), value.get("knowledge")) {
        (Some(_), Some(_)) => Some("已保存候选与研究发现"),
        (Some(_), None) => Some("仿真完成，候选已保存"),
        (None, Some(_)) if value["knowledge"]["only"] == true => Some("研究发现已保存，沿用原策略"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Experiment {
        Experiment {
            id: 1,
            revision: 1,
            seed: 42,
            limit: 0,
            members: std::array::from_fn(|i| Researcher {
                name: format!("R{i}"),
                adapter: "codex".into(),
                model: String::new(),
            }),
            task: None,
            rounds: vec![],
            pending: Some(Default::default()),
            reviews: vec![],
        }
    }
    #[test]
    fn a_round_can_finish_with_only_findings_and_survive_restart() {
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        let mut store = History::open(root.clone()).unwrap();
        store.save(sample()).unwrap();
        let mut item = json!({"knowledge":{"only":true,"claim":"测试结论","scope":"条件","evidence":"证据"},"note":"报告"});
        assert!(completion(&item).is_some());
        for seat in 0..4 {
            store.record(1, seat, item.clone()).unwrap();
        }
        let restored = History::open(root.clone()).unwrap().editable(1, 2).unwrap();
        assert!(restored.pending.is_none());
        assert_eq!(restored.rounds[0][0], item);
        assert_eq!(
            knowledge::digest(&restored.rounds)
                .matches("测试结论")
                .count(),
            4
        );
        item["knowledge"]["only"] = json!(false);
        assert!(completion(&item).is_none());
        item["paths"] = json!(vec!["path"; 12]);
        assert!(completion(&item).is_some());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn validation_survives_concurrent_deliveries_and_restart() {
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        let mut store = History::open(root.clone()).unwrap();
        store.save(sample()).unwrap();
        let request = |id: &str| {
            serde_json::from_value(
                json!({"seed":12345,"count":10,"round":0,"ids":[id,"base","base","base"]}),
            )
            .unwrap()
        };
        assert!(store.check_versions(1, &request("unknown")).is_err());
        assert_eq!(store.check_versions(1, &request("base")).unwrap(), 42);
        store.record(1, 0, json!({"id":"first"})).unwrap();
        let review=serde_json::from_value(json!({"seed":12345,"count":10,"round":0,"ids":["base","base","base","base"],"time":123,"results":[{"min":1,"max":8,"mean":5.2,"survived":5},null,null,null]})).unwrap();
        store.add_review(1, review).unwrap();
        for i in 1..4 {
            store.record(1, i, json!({"id":"version"})).unwrap();
        }
        let restored = History::open(root.clone()).unwrap();
        let item = restored.editable(1, 2).unwrap();
        assert_eq!(item.rounds[0][0]["id"], "first");
        assert!(validation::feedback(&item.reviews, 0, "base").contains("5.20"));
        assert!(validation::feedback(&item.reviews, 0, "first").is_empty());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn completed_reports_survive_reopen_and_stale_writes_are_rejected() {
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        let mut store = History::open(root.clone()).unwrap();
        store.save(sample()).unwrap();
        assert!(store.editable(1, 1).is_err());
        let text = "完整报告".repeat(1000);
        for seat in [2, 0, 3, 1] {
            store
                .record(1, seat, json!({"id":seat,"note":text}))
                .unwrap();
        }
        let restored = History::open(root.clone()).unwrap();
        assert!(restored.editable(1, 1).is_err());
        let item = restored.editable(1, 2).unwrap();
        assert_eq!(item.rounds.len(), 1);
        for (i, c) in item.rounds[0].iter().enumerate() {
            assert_eq!(c["id"], i);
            assert_eq!(c["note"], text);
        }
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn restart_keeps_partial_deliveries_without_replaying_model_calls() {
        let root = env::temp_dir().join(Uuid::new_v4().to_string());
        let mut store = History::open(root.clone()).unwrap();
        store.save(sample()).unwrap();
        store
            .record(1, 2, json!({"id":"saved","note":"完成"}))
            .unwrap();
        for _ in 0..2 {
            let item = History::open(root.clone()).unwrap().editable(1, 2).unwrap();
            assert_eq!(item.rounds.len(), 1);
            assert_eq!(item.rounds[0][2]["note"], "完成");
            assert!(item.rounds[0][1]["error"].is_string());
        }
        fs::remove_dir_all(root).unwrap();
    }
}
