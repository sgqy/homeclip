use std::{convert::Infallible, time::Duration};

use axum::{
    extract::{Query, State},
    http::HeaderMap,
    response::sse::{Event, KeepAlive, Sse},
};
use futures_util::Stream;
use serde::{Deserialize, Serialize};

use crate::{db, state::AppState};

#[derive(Debug, Deserialize)]
pub(crate) struct EventQuery {
    after: Option<i64>,
}

#[derive(Debug, Serialize)]
struct Change {
    id: i64,
    kind: String,
    message_id: i64,
}

/// Replays `events` rows after the cursor, then waits for new commits.
pub(crate) async fn subscribe(
    State(state): State<AppState>,
    Query(query): Query<EventQuery>,
    headers: HeaderMap,
) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut cursor = headers
        .get("last-event-id")
        .and_then(|v| v.to_str().ok()?.parse::<i64>().ok())
        .or(query.after)
        .unwrap_or(0)
        .max(0);
    // Subscribe before reading SQLite so a concurrent commit cannot be missed.
    let mut wake = state.changes.subscribe();
    let mut stopping = state.stopping.subscribe();
    let stream = async_stream::stream! {
        while !*stopping.borrow() {
            let result = state.db.call(move |db| {
                let changes = db
                    .prepare("SELECT id, kind, message_id FROM events WHERE id > ?1 ORDER BY id LIMIT 100")?
                    .query_map([cursor], |r| Ok(Change { id: r.get(0)?, kind: r.get(1)?, message_id: r.get(2)? }))?
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                Ok((db::latest_event(db)?, changes))
            }).await;
            let (latest, changes) = match result {
                Ok(result) => result,
                Err(error) => {
                    tracing::warn!(?error, "event stream interrupted");
                    break;
                }
            };
            if cursor > latest {
                // The cursor came from another database; tell the client to reload.
                cursor = latest;
                yield Ok(Event::default().event("reset").id(cursor.to_string()).data("{}"));
            } else if !changes.is_empty() {
                for change in changes {
                    cursor = change.id;
                    if let Ok(event) = Event::default().event("change").id(cursor.to_string()).json_data(change) {
                        yield Ok(event);
                    }
                }
                continue;
            }
            tokio::select! {
                result = wake.changed() => if result.is_err() { break },
                _ = stopping.changed() => break,
            }
        }
    };
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}
