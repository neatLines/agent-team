use super::*;
use axum::{
    Router,
    extract::Path,
    http::header,
    response::Html,
    routing::{MethodRouter, get, post},
};

fn javascript(source: &'static str) -> MethodRouter<Lab> {
    get(move || async move { ([(header::CONTENT_TYPE, "text/javascript")], source) })
}

async fn activity(State(lab): State<Lab>) -> Json<Value> {
    let seats = lab.monitors.each_ref().map(|m| m.snapshot());
    let experiments = lab.history.lock().await.list();
    Json(json!({
        "now": activity::now(),
        "seats": seats,
        "experiments": experiments,
        "research_seconds": RESEARCH_SECONDS,
    }))
}

async fn policy(State(lab): State<Lab>, Path(id): Path<String>) -> Result<String, StatusCode> {
    read_version(&lab, &id, None).map_err(|_| StatusCode::NOT_FOUND)
}

pub fn app(lab: Lab, adapters: BTreeMap<String, String>, example: Option<Value>) -> Router {
    Router::new()
        .route(
            "/",
            get(|| async { Html(include_str!("../web/index.html")) }),
        )
        .route(
            "/style.css",
            get(|| async {
                (
                    [(header::CONTENT_TYPE, "text/css")],
                    include_str!("../web/style.css"),
                )
            }),
        )
        .route("/app.mjs", javascript(include_str!("../web/app.mjs")))
        .route("/engine.mjs", javascript(include_str!("../web/engine.mjs")))
        .route(
            "/snake/engine.mjs",
            javascript(include_str!("../tasks/snake/engine.mjs")),
        )
        .route(
            "/snake/view.mjs",
            javascript(include_str!("../tasks/snake/view.mjs")),
        )
        .route(
            "/snake/policy.mjs",
            javascript(include_str!("../tasks/snake/policy.mjs")),
        )
        .route("/adapters", get(move || async move { Json(adapters) }))
        .route("/example", get(move || async move { Json(example) }))
        .route("/activity", get(activity))
        .route("/policies/{id}", get(policy))
        .route("/tasks/snake", get(|| async { Json(task::snake()) }))
        .route("/tasks/design", post(task::design))
        .route("/tasks/preview", post(task::preview))
        .route("/validate", post(validation::validate))
        .route(
            "/experiments",
            get(|State(lab): State<Lab>| async move { Json(lab.history.lock().await.list()) })
                .post(history::create),
        )
        .route(
            "/experiments/{id}",
            get(history::get_record).put(history::update),
        )
        .route("/experiments/{id}/round", post(history::start))
        .route(
            "/experiments/{id}/validations",
            get(history::reviews).post(validation::check),
        )
        .with_state(lab)
}
