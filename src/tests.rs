use std::time::Duration;

use axum::{
    Router,
    body::{Body, Bytes},
    http::{Request, StatusCode},
    response::Response,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tower::ServiceExt;

use crate::{app, files::CHUNK_SIZE, state::AppState};

const CHUNK: usize = CHUNK_SIZE as usize;

struct Harness {
    router: Router,
    state: AppState,
    directory: TempDir,
}

impl Harness {
    fn new() -> Self {
        let directory = TempDir::new().unwrap();
        let state = AppState::open(directory.path()).unwrap();
        let router = app::router(state.clone(), directory.path());
        Self {
            router,
            state,
            directory,
        }
    }

    fn restart(&mut self) {
        self.state = AppState::open(self.directory.path()).unwrap();
        self.router = app::router(self.state.clone(), self.directory.path());
    }

    async fn send(&self, request: Request<Body>) -> Response {
        self.router.clone().oneshot(request).await.unwrap()
    }

    async fn request(&self, method: &str, path: &str, input: Value) -> Response {
        self.send(
            Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .body(Body::from(input.to_string()))
                .unwrap(),
        )
        .await
    }

    async fn json(&self, method: &str, path: &str, input: Value) -> Value {
        let response = self.request(method, path, input).await;
        assert!(
            response.status().is_success(),
            "{method} {path}: {}",
            response.status()
        );
        json_body(response).await
    }

    async fn create_upload(&self, name: &str, data: &[u8]) -> String {
        let input = json!({"name": name, "size": data.len(), "sha256": sha(data)});
        self.json("POST", "/api/uploads", input).await["id"]
            .as_str()
            .unwrap()
            .into()
    }

    async fn part(&self, id: &str, offset: usize, data: impl Into<Body>) -> Response {
        self.send(
            Request::builder()
                .method("PUT")
                .uri(format!("/api/uploads/{id}/chunks/{offset}"))
                .body(data.into())
                .unwrap(),
        )
        .await
    }

    async fn complete(&self, id: &str) -> Response {
        self.request("POST", &format!("/api/uploads/{id}/complete"), json!(null))
            .await
    }

    /// Upload, verify and return the ID of a small single-chunk file.
    async fn ready_file(&self, name: &str, data: &'static str) -> String {
        let id = self.create_upload(name, data.as_bytes()).await;
        if !data.is_empty() {
            assert_eq!(self.part(&id, 0, data).await.status(), StatusCode::OK);
        }
        assert_eq!(self.complete(&id).await.status(), StatusCode::OK);
        id
    }

    async fn message(&self, input: Value) -> Value {
        self.json("POST", "/api/messages", input).await
    }

    async fn delete(&self, path: &str) -> StatusCode {
        self.request("DELETE", path, json!(null)).await.status()
    }

    async fn download(&self, id: &str) -> Bytes {
        let response = self
            .request("GET", &format!("/api/files/{id}/content"), json!(null))
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        response.into_body().collect().await.unwrap().to_bytes()
    }

    fn stored_files(&self) -> usize {
        std::fs::read_dir(self.directory.path().join("files"))
            .unwrap()
            .count()
    }
}

async fn json_body(response: Response) -> Value {
    serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
}

fn sha(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

#[tokio::test]
async fn out_of_order_chunks_resume_after_restart_and_download_by_range() {
    let mut h = Harness::new();
    let mut original = vec![7; 2 * CHUNK];
    original.extend_from_slice(b"hello world");
    let id = h.create_upload("家庭.bin", &original).await;

    let tail = json_body(h.part(&id, 2 * CHUNK, "hello world").await).await;
    assert_eq!(tail["received"], 0);
    assert_eq!(tail["uploaded"], 11);
    assert_eq!(h.complete(&id).await.status(), StatusCode::CONFLICT);

    h.restart();
    assert_eq!(
        h.part(&id, 0, vec![7; CHUNK]).await.status(),
        StatusCode::OK
    );
    // A retried chunk behind the contiguous prefix is acknowledged without rewriting.
    assert_eq!(h.part(&id, 0, "ignored").await.status(), StatusCode::OK);
    let progress = json_body(h.part(&id, CHUNK, vec![7; CHUNK]).await).await;
    assert_eq!(progress["received"], original.len());

    let done = json_body(h.complete(&id).await).await;
    assert_eq!(done["sha256"], sha(&original));
    assert_eq!(
        json_body(h.complete(&id).await).await,
        done,
        "completion is idempotent"
    );
    let leftover = h
        .state
        .db
        .call(|db| {
            Ok(db.query_row("SELECT COUNT(*) FROM upload_parts", [], |r| {
                r.get::<_, u64>(0)
            })?)
        })
        .await
        .unwrap();
    assert_eq!(leftover, 0, "merged parts must not accumulate");

    let range = |range: String| {
        Request::builder()
            .uri(format!("/api/files/{id}/content"))
            .header("range", range)
            .body(Body::empty())
            .unwrap()
    };
    let response = h.send(range("bytes=-5".into())).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        response.into_body().collect().await.unwrap().to_bytes(),
        "world"
    );
    let response = h
        .send(range(format!("bytes={}-", original.len() + 1)))
        .await;
    assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);

    let response = h
        .request(
            "GET",
            &format!("/api/files/{id}/content?download=1"),
            json!(null),
        )
        .await;
    let disposition = response.headers()["content-disposition"].to_str().unwrap();
    assert!(
        disposition.starts_with("attachment; filename*=UTF-8''%E5%AE%B6"),
        "{disposition}"
    );
    assert_eq!(
        response.into_body().collect().await.unwrap().to_bytes(),
        original
    );
}

#[tokio::test]
async fn invalid_or_broken_chunks_do_not_advance_progress() {
    let h = Harness::new();
    let id = h.create_upload("small.bin", b"abcd").await;
    for (offset, data) in [(1, "bcd"), (4, "e"), (0, "abc"), (0, "abcde")] {
        assert_eq!(
            h.part(&id, offset, data).await.status(),
            StatusCode::BAD_REQUEST
        );
    }
    let broken = futures_util::stream::iter([
        Ok(Bytes::from_static(b"ab")),
        Err(std::io::Error::other("connection lost")),
    ]);
    assert_eq!(
        h.part(&id, 0, Body::from_stream(broken)).await.status(),
        StatusCode::INTERNAL_SERVER_ERROR
    );
    let progress = h
        .json("GET", &format!("/api/uploads/{id}"), json!(null))
        .await;
    assert_eq!(progress["uploaded"], 0);
    assert_eq!(h.part(&id, 0, "abcd").await.status(), StatusCode::OK);
    assert_eq!(h.complete(&id).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn chunks_of_one_file_are_written_concurrently() {
    let h = Harness::new();
    let mut original = vec![7; CHUNK];
    original.extend_from_slice(b"end");
    let id = h.create_upload("parallel.bin", &original).await;
    let (started, running) = tokio::sync::oneshot::channel();
    let (release, proceed) = tokio::sync::oneshot::channel();
    let slow = Body::from_stream(async_stream::stream! {
        yield Ok::<_, std::io::Error>(Bytes::from(vec![7; 64 * 1024]));
        started.send(()).unwrap();
        proceed.await.unwrap();
        yield Ok(Bytes::from(vec![7; CHUNK - 64 * 1024]));
    });
    let (head, ()) = tokio::join!(h.part(&id, 0, slow), async {
        running.await.unwrap();
        let tail = tokio::time::timeout(Duration::from_secs(3), h.part(&id, CHUNK, "end"))
            .await
            .expect("another chunk must finish while the first is still streaming");
        assert_eq!(tail.status(), StatusCode::OK);
        release.send(()).unwrap();
    });
    assert_eq!(json_body(head).await["received"], CHUNK + 3);
    assert_eq!(
        json_body(h.complete(&id).await).await["sha256"],
        sha(&original)
    );
}

#[tokio::test]
async fn hash_mismatch_is_rejected_reset_and_retryable() {
    let h = Harness::new();
    let bad = h
        .request(
            "POST",
            "/api/uploads",
            json!({"name": "x", "size": 4, "sha256": "invalid"}),
        )
        .await;
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);

    let id = h.create_upload("checked.bin", b"good").await;
    assert_eq!(h.part(&id, 0, "evil").await.status(), StatusCode::OK);
    assert_eq!(
        h.complete(&id).await.status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let progress = h
        .json("GET", &format!("/api/uploads/{id}"), json!(null))
        .await;
    assert!(progress["sha256"].is_null());
    assert_eq!(progress["received"], 0);
    let response = h
        .request("GET", &format!("/api/files/{id}/content"), json!(null))
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let response = h
        .request(
            "POST",
            "/api/messages",
            json!({"client_id": "x", "attachments": [id]}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);

    assert_eq!(h.part(&id, 0, "good").await.status(), StatusCode::OK);
    assert_eq!(
        json_body(h.complete(&id).await).await["sha256"],
        sha(b"good")
    );
}

#[tokio::test]
async fn messages_are_idempotent_atomic_editable_searchable_and_paged() {
    let h = Harness::new();
    let file = h.ready_file("notes.txt", "attachment").await;
    let input = json!({"client_id": "first", "text": "  原始文字\n", "attachments": [file]});
    let first = h.message(input.clone()).await;
    assert_eq!(
        h.message(input).await,
        first,
        "a retried send returns the same message"
    );
    assert_eq!(first["text"], "  原始文字\n");
    assert_eq!(first["attachments"][0]["sha256"], sha(b"attachment"));

    let response = h
        .request(
            "POST",
            "/api/messages",
            json!({"client_id": "bad", "attachments": [file, "missing"]}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let response = h
        .request(
            "POST",
            "/api/messages",
            json!({"client_id": "empty", "text": " "}),
        )
        .await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);

    let first_id = first["id"].as_i64().unwrap();
    let reply = h
        .message(json!({"client_id": "second", "text": "reply", "reply_to": first_id}))
        .await;
    assert_eq!(reply["reply_excerpt"], "  原始文字\n");

    let search = h.json("GET", "/api/messages?q=NOTES", json!(null)).await;
    assert_eq!(
        search["messages"].as_array().unwrap().len(),
        1,
        "failed send rolled back"
    );
    let page = h.json("GET", "/api/messages?limit=1", json!(null)).await;
    assert_eq!(page["messages"][0]["id"], reply["id"]);
    let older = h
        .json(
            "GET",
            &format!("/api/messages?limit=1&before={}", page["next_before"]),
            json!(null),
        )
        .await;
    assert_eq!(older["messages"][0]["id"], first_id);
    assert!(older["next_before"].is_null());

    let edited = h
        .json(
            "PATCH",
            &format!("/api/messages/{first_id}"),
            json!({"text": "edited"}),
        )
        .await;
    assert_eq!(edited["text"], "edited");
    assert_eq!(edited["attachments"], first["attachments"]);

    assert_eq!(
        h.delete(&format!("/api/messages/{first_id}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(h.stored_files(), 0);
    let reply = h
        .json(
            "GET",
            &format!("/api/messages/{}", reply["id"]),
            json!(null),
        )
        .await;
    assert!(reply["reply_to"].is_null());
}

#[tokio::test]
async fn identical_bytes_are_stored_once_until_the_last_reference_goes() {
    let h = Harness::new();
    let original = h.ready_file("original.txt", "shared bytes").await;
    let alias = h.create_upload("renamed.txt", b"shared bytes").await;
    let reused = h
        .json("GET", &format!("/api/uploads/{alias}"), json!(null))
        .await;
    assert_eq!(reused["name"], "renamed.txt");
    assert_eq!(
        reused["sha256"],
        sha(b"shared bytes"),
        "instant upload is already verified"
    );
    assert_eq!(h.stored_files(), 1);

    let one = h
        .message(json!({"client_id": "one", "attachments": [original]}))
        .await;
    let two = h
        .message(json!({"client_id": "two", "attachments": [original, alias]}))
        .await;
    assert_eq!(
        h.delete(&format!("/api/uploads/{original}")).await,
        StatusCode::CONFLICT,
        "attached files cannot be cancelled"
    );

    h.delete(&format!("/api/messages/{}", one["id"])).await;
    assert_eq!(h.download(&original).await, "shared bytes");
    let draft = h.create_upload("draft.txt", b"shared bytes").await;
    h.delete(&format!("/api/messages/{}", two["id"])).await;
    assert_eq!(
        h.download(&draft).await,
        "shared bytes",
        "an unsent draft keeps the bytes"
    );
    assert_eq!(
        h.delete(&format!("/api/uploads/{draft}")).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(h.stored_files(), 0);
}

#[tokio::test]
async fn simultaneous_identical_uploads_converge_on_one_file() {
    let h = Harness::new();
    let first = h.create_upload("first.txt", b"identical").await;
    let second = h.create_upload("second.txt", b"identical").await;
    let (a, b) = tokio::join!(
        h.part(&first, 0, "identical"),
        h.part(&second, 0, "identical")
    );
    assert_eq!((a.status(), b.status()), (StatusCode::OK, StatusCode::OK));
    assert_eq!(h.stored_files(), 2);
    let (a, b) = tokio::join!(h.complete(&first), h.complete(&second));
    assert_eq!((a.status(), b.status()), (StatusCode::OK, StatusCode::OK));
    assert_eq!(h.stored_files(), 1);
    h.delete(&format!("/api/uploads/{first}")).await;
    assert_eq!(h.download(&second).await, "identical");
}

#[tokio::test]
async fn empty_files_cancellation_and_orphan_sweep() {
    let mut h = Harness::new();
    let empty = h.ready_file("empty.txt", "").await;
    let status = h
        .json("GET", &format!("/api/uploads/{empty}"), json!(null))
        .await;
    assert_eq!(status["sha256"], sha(b""));

    let pending = h.create_upload("pending.bin", b"abc").await;
    assert_eq!(
        h.delete(&format!("/api/uploads/{pending}")).await,
        StatusCode::NO_CONTENT
    );
    assert!(!h.state.file_path(&pending).exists());
    let response = h
        .request("GET", &format!("/api/uploads/{pending}"), json!(null))
        .await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    std::fs::write(h.state.file_path("stray"), b"left behind").unwrap();
    h.restart();
    assert!(!h.state.file_path("stray").exists());
    assert!(h.state.file_path(&empty).exists());
}

#[tokio::test]
async fn sse_replays_from_last_event_id_and_closes_on_shutdown() {
    let h = Harness::new();
    h.message(json!({"client_id": "1", "text": "a"})).await;
    let cursor = h.json("GET", "/api/messages", json!(null)).await["cursor"]
        .as_i64()
        .unwrap();
    h.message(json!({"client_id": "2", "text": "b"})).await;
    let response = h
        .send(
            Request::builder()
                .uri("/api/events?after=0")
                .header("last-event-id", cursor)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    let mut body = response.into_body();
    let frame = tokio::time::timeout(Duration::from_secs(2), body.frame())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let text = String::from_utf8(frame.into_data().unwrap().to_vec()).unwrap();
    assert!(text.contains("event: change"), "{text}");
    assert!(text.contains(&format!("id: {}", cursor + 1)), "{text}");
    assert!(text.contains("\"message_id\":2"), "{text}");

    h.state.stopping.send_replace(true);
    let end = tokio::time::timeout(Duration::from_secs(1), body.frame())
        .await
        .expect("SSE must end so graceful shutdown can finish");
    assert!(end.is_none());
}

#[test]
fn old_schema_is_refused() {
    let directory = TempDir::new().unwrap();
    let db = rusqlite::Connection::open(directory.path().join("homeclip.sqlite3")).unwrap();
    db.pragma_update(None, "user_version", 3).unwrap();
    drop(db);
    assert!(AppState::open(directory.path()).is_err());
}
