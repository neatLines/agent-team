use super::*;
use axum::response::sse::{Event as SseEvent, Sse};
use std::time::Duration;
fn key(row: &Value) -> (&Value, &Value) {
    (&row["session"], &row["request"])
}

// Elapsed time advances in the browser between meaningful updates.
fn delta(previous: &[Value], current: &[Value]) -> Option<Value> {
    let old: std::collections::HashMap<_, _> = previous.iter().map(|row| (key(row), row)).collect();
    let rows = current
        .iter()
        .filter(|row| {
            let Some(before) = old.get(&key(row)) else {
                return true;
            };
            row.as_object().is_none_or(|fields| {
                fields
                    .iter()
                    .any(|(k, v)| k != "elapsed_ms" && before.get(k) != Some(v))
            })
        })
        .collect::<Vec<_>>();
    if !previous.iter().map(key).eq(current.iter().map(key)) {
        let order = current.iter().map(key).collect::<Vec<_>>();
        Some(json!({"order":order,"rows":rows}))
    } else if rows.is_empty() {
        None
    } else {
        Some(json!({"rows":rows}))
    }
}

pub(super) async fn stream(State(app): State<App>) -> impl axum::response::IntoResponse {
    Sse::new(async_stream::stream! {
        let mut previous: Option<Vec<Value>> = None;
        loop {
            let mut pause = 1500;
            if let Ok(rows) = app.client.activity(100).await {
                let current = rows.into_iter().filter(|x| x.agent.starts_with("team-"))
                    .map(|row| json!(row)).collect::<Vec<_>>();
                if current.iter().any(|row| matches!(row["status"].as_str(),
                    Some("pending" | "cancelling" | "pausing" | "paused" | "resuming"))) {
                    pause = 400;
                }
                let event = match &previous {
                    None => Some(SseEvent::default().data(json!(current).to_string())),
                    Some(old) => delta(old, &current).map(|patch|
                        SseEvent::default().event("patch").data(patch.to_string())),
                };
                previous = Some(current);
                if let Some(event) = event {
                    yield Ok::<_, std::convert::Infallible>(event);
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
#[derive(Deserialize)]
pub(super) struct Target {
    turn: i64,
}
pub(super) async fn interrupt(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(t): Json<Target>,
) -> Result<StatusCode> {
    session(&app, id)?
        .interrupt(&format!("turn/{}", t.turn))
        .await
        .map_err(|_| CONFLICT)?;
    Ok(StatusCode::ACCEPTED)
}
pub(super) async fn pause(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(t): Json<Target>,
) -> Result<StatusCode> {
    session(&app, id)?
        .pause(&format!("turn/{}", t.turn))
        .await
        .map_err(|_| CONFLICT)?;
    Ok(StatusCode::ACCEPTED)
}
pub(super) async fn resume(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(t): Json<Target>,
) -> Result<StatusCode> {
    session(&app, id)?
        .resume(&format!("turn/{}", t.turn))
        .await
        .map_err(|_| CONFLICT)?;
    Ok(StatusCode::ACCEPTED)
}

/// Only the latest failed delivery may reset an idle native conversation.
pub(super) async fn reset(
    State(app): State<App>,
    Path(id): Path<i64>,
    Json(t): Json<Target>,
) -> Result<StatusCode> {
    let s = session(&app, id)?;
    let db = app.db.lock().map_err(|_| ERR)?;
    let allowed:bool=db.query_row("SELECT EXISTS(SELECT 1 FROM turns t JOIN dispatch d ON t.id=d.turn
        WHERE t.id=? AND t.session=? AND d.state='recovery_required'
        AND NOT EXISTS(SELECT 1 FROM turns newer JOIN dispatch n ON newer.id=n.turn
        WHERE newer.room=t.room AND newer.target=t.target AND (n.state IN ('running','queued') OR (newer.session=t.session AND newer.id>t.id))))",
        params![t.turn,id],|r|r.get(0)).map_err(|_|ERR)?;
    if !allowed {
        return Err(CONFLICT);
    }
    s.reset_context().map_err(|_| CONFLICT)?;
    db.execute(
        "UPDATE dispatch SET state='context_reset' WHERE turn=?",
        [t.turn],
    )
    .map_err(|_| ERR)?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deltas_skip_clock_ticks_and_preserve_order_and_final_duration() {
        let done =
            json!({"session":1,"request":"a","status":"done","elapsed_ms":5,"text":"history"});
        let mut row =
            json!({"session":2,"request":"a","status":"pending","elapsed_ms":20,"text":"go"});
        let prev = vec![row.clone(), done.clone()];
        row["elapsed_ms"] = json!(500);
        assert!(delta(&prev, &[row.clone(), done.clone()]).is_none());
        row["text"] = json!("going");
        let patch = delta(&prev, &[row.clone(), done.clone()]).unwrap();
        assert_eq!(patch, json!({"rows":[row]}));
        let before = vec![row.clone(), done.clone()];
        row["status"] = json!("done");
        assert_eq!(
            delta(&before, std::slice::from_ref(&row)),
            Some(json!({"order":[[2,"a"]],"rows":[row]}))
        );
        assert_eq!(delta(&before, &[]), Some(json!({"order":[],"rows":[]})));
        assert_eq!(
            delta(&[], std::slice::from_ref(&done)),
            Some(json!({"order":[[1,"a"]],"rows":[done]}))
        );
    }
}
