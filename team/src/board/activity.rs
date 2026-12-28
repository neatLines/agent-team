use super::*;
use axum::response::sse::{Event as SseEvent, Sse};
use std::time::Duration;
pub(super) async fn stream(State(app): State<App>) -> impl axum::response::IntoResponse {
    Sse::new(async_stream::stream! {
    let mut last=String::new();
    loop{
    let mut pause=1500;
    if let Ok(rows)=app.client.activity().await{
    let filtered=rows.into_iter().filter(|x|x.agent.starts_with("team-")).collect::<Vec<_>>();
    if filtered.iter().any(|x|matches!(x.status.as_str(),"pending"|"cancelling"|"pausing"|"paused"|"resuming")){pause=200;}
    let s=json!(filtered).to_string();
    if s!=last{
    yield Ok::<_,std::convert::Infallible>(SseEvent::default().data(s.clone())); last=s;
    }
    }
    tokio::time::sleep(Duration::from_millis(pause)).await;
    }
    })
    .keep_alive(Default::default())
}
fn session(app: &App, id: i64) -> Result<managed_agents_sdk::sessions::Session> {
    let session = app.client.get_session(id).map_err(|_| BAD)?;
    if !session.agent.id.starts_with("team-") {
        return Err(BAD);
    }
    Ok(session)
}
pub(super) async fn interrupt(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode> {
    session(&app, id)?.interrupt().await.map_err(|_| CONFLICT)?;
    Ok(StatusCode::ACCEPTED)
}
pub(super) async fn pause(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode> {
    session(&app, id)?.pause().await.map_err(|_| CONFLICT)?;
    Ok(StatusCode::ACCEPTED)
}
pub(super) async fn resume(State(app): State<App>, Path(id): Path<i64>) -> Result<StatusCode> {
    session(&app, id)?.resume().await.map_err(|_| CONFLICT)?;
    Ok(StatusCode::ACCEPTED)
}
