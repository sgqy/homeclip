//! Chunked, resumable uploads with content deduplication, and downloads.
//!
//! The browser declares the SHA-256 up front. If identical verified bytes already exist,
//! the upload is done immediately. Otherwise chunks are written straight into
//! `files/<id>` in any order, and completion re-hashes the file before it can be attached.

use std::io::BufReader;

use axum::{
    Json,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderValue, Request, StatusCode, header},
    response::Response,
};
use futures_util::StreamExt;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncSeekExt, AsyncWriteExt, BufWriter};
use tower_http::services::ServeFile;
use uuid::Uuid;

use crate::{
    db,
    error::{ApiError, Result},
    state::AppState,
};

/// Size of every chunk except the last. Must match `CHUNK_SIZE` in `web/src/useUploads.ts`.
pub(crate) const CHUNK_SIZE: u64 = 8 * 1024 * 1024;
const WRITE_BUFFER_SIZE: usize = 1024 * 1024;

#[derive(Debug, Serialize)]
pub(crate) struct Upload {
    id: String,
    name: String,
    size: u64,
    mime: String,
    /// Contiguous bytes committed from the start of the file.
    received: u64,
    /// All committed bytes, including chunks past a gap.
    uploaded: u64,
    /// Set once the server has verified the bytes.
    sha256: Option<String>,
    #[serde(skip)]
    expected_sha256: String,
    #[serde(skip)]
    blob_id: Option<String>,
}

async fn upload(state: &AppState, id: String) -> Result<Upload> {
    state
        .db
        .call(move |db| {
            db.query_row(
                "SELECT id, name, size, mime, received, sha256, blob_id,
                    received + COALESCE((SELECT SUM(length) FROM upload_parts WHERE file_id = files.id), 0)
                 FROM files WHERE id = ?1",
                [id],
                |r| {
                    let expected_sha256: String = r.get(5)?;
                    let blob_id: Option<String> = r.get(6)?;
                    Ok(Upload {
                        id: r.get(0)?,
                        name: r.get(1)?,
                        size: r.get(2)?,
                        mime: r.get(3)?,
                        received: r.get(4)?,
                        uploaded: r.get(7)?,
                        sha256: blob_id.as_ref().map(|_| expected_sha256.clone()),
                        expected_sha256,
                        blob_id,
                    })
                },
            )
            .optional()?
            .ok_or_else(ApiError::missing)
        })
        .await
}

#[derive(Debug, Deserialize)]
pub(crate) struct NewUpload {
    name: String,
    size: u64,
    sha256: String,
}

pub(crate) async fn create(
    State(state): State<AppState>,
    Json(input): Json<NewUpload>,
) -> Result<Json<Upload>> {
    if input.name.is_empty() || input.name.len() > 4096 || input.size > i64::MAX as u64 {
        return Err(ApiError::bad("文件名或文件大小无效"));
    }
    if input.sha256.len() != 64 || !input.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::bad("需要完整的 SHA-256 十六进制摘要"));
    }
    let id = Uuid::new_v4().to_string();
    let mime = mime_guess::from_path(&input.name)
        .first_or_octet_stream()
        .to_string();
    let key = id.clone();
    let reused = state
        .db
        .call(move |db| {
            let hash = input.sha256.to_ascii_lowercase();
            let blob_id: Option<String> = db
                .query_row(
                    "SELECT id FROM blobs WHERE sha256 = ?1 AND size = ?2",
                    params![hash, input.size],
                    |r| r.get(0),
                )
                .optional()?;
            let received = if blob_id.is_some() { input.size } else { 0 };
            db.execute(
                "INSERT INTO files(id, name, size, mime, sha256, received, blob_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![key, input.name, input.size, mime, hash, received, blob_id],
            )?;
            Ok(blob_id.is_some())
        })
        .await?;
    if !reused {
        let created = tokio::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(state.file_path(&id))
            .await;
        if let Err(error) = created {
            let key = id.clone();
            state
                .db
                .call(move |db| Ok(db.execute("DELETE FROM files WHERE id = ?1", [key])?))
                .await?;
            return Err(error.into());
        }
    }
    Ok(Json(upload(&state, id).await?))
}

pub(crate) async fn status(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Upload>> {
    Ok(Json(upload(&state, id).await?))
}

/// `PUT /api/uploads/{id}/chunks/{offset}`. Chunks may arrive concurrently and in any order.
pub(crate) async fn put_chunk(
    State(state): State<AppState>,
    Path((id, offset)): Path<(String, u64)>,
    body: Body,
) -> Result<Json<Upload>> {
    // Run detached so a dropped connection cannot release the lock mid-write.
    tokio::spawn(write_chunk(state, id, offset, body)).await?
}

async fn write_chunk(state: AppState, id: String, offset: u64, body: Body) -> Result<Json<Upload>> {
    let _guard = state.lock(&id).read().await;
    let current = upload(&state, id.clone()).await?;
    if current.blob_id.is_some() || offset < current.received {
        // Already verified, or a retry of a committed chunk after a lost response.
        return Ok(Json(current));
    }
    if offset >= current.size || !offset.is_multiple_of(CHUNK_SIZE) {
        return Err(ApiError::bad("分片位置无效"));
    }
    let length = CHUNK_SIZE.min(current.size - offset);

    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .open(state.file_path(&id))
        .await?;
    file.seek(std::io::SeekFrom::Start(offset)).await?;
    file.set_max_buf_size(WRITE_BUFFER_SIZE);
    let mut file = BufWriter::with_capacity(WRITE_BUFFER_SIZE, file);
    let mut stream = body.into_data_stream();
    let result: Result<()> = async {
        let mut written = 0u64;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(ApiError::internal)?;
            written += chunk.len() as u64;
            if written > length {
                return Err(ApiError::bad("分片长度不符"));
            }
            file.write_all(&chunk).await?;
        }
        if written != length {
            return Err(ApiError::bad("分片长度不符"));
        }
        file.flush().await?;
        Ok(file.get_ref().sync_data().await?)
    }
    .await;
    if let Err(error) = result {
        // Let an in-flight write finish before the lock is released. The bytes stay
        // uncommitted, so a retry overwrites them and completion cannot accept them.
        let _ = file.flush().await;
        return Err(error);
    }

    let key = id.clone();
    state
        .db
        .call(move |db| {
            let tx = db.transaction()?;
            let mut received: u64 =
                tx.query_row("SELECT received FROM files WHERE id = ?1", [&key], |r| {
                    r.get(0)
                })?;
            if offset >= received {
                tx.execute(
                    "INSERT OR IGNORE INTO upload_parts(file_id, offset, length) VALUES (?1, ?2, ?3)",
                    params![key, offset, length],
                )?;
                // Fold parts that now touch the contiguous prefix into `received`.
                while let Some(length) = tx
                    .query_row(
                        "DELETE FROM upload_parts WHERE file_id = ?1 AND offset = ?2 RETURNING length",
                        params![key, received],
                        |r| r.get::<_, u64>(0),
                    )
                    .optional()?
                {
                    received += length;
                }
                tx.execute(
                    "UPDATE files SET received = ?1 WHERE id = ?2",
                    params![received, key],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(upload(&state, id).await?))
}

/// Re-hash the uploaded file and accept it only if it matches the declared SHA-256.
pub(crate) async fn complete(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Upload>> {
    tokio::spawn(complete_inner(state, id)).await?
}

async fn complete_inner(state: AppState, id: String) -> Result<Json<Upload>> {
    let _guard = state.lock(&id).write().await;
    let current = upload(&state, id.clone()).await?;
    if current.blob_id.is_some() {
        return Ok(Json(current));
    }
    if current.received != current.size {
        return Err(ApiError::conflict("文件还未传完"));
    }
    let path = state.file_path(&id);
    let hash = tokio::task::spawn_blocking(move || -> Result<String> {
        let mut input = BufReader::with_capacity(256 * 1024, std::fs::File::open(path)?);
        let mut hasher = Sha256::new();
        std::io::copy(&mut input, &mut hasher)?;
        Ok(format!("{:x}", hasher.finalize()))
    })
    .await??;

    let key = id.clone();
    if hash != current.expected_sha256 {
        state
            .db
            .call(move |db| {
                let tx = db.transaction()?;
                tx.execute("UPDATE files SET received = 0 WHERE id = ?1", [&key])?;
                tx.execute("DELETE FROM upload_parts WHERE file_id = ?1", [&key])?;
                tx.commit()?;
                Ok(())
            })
            .await?;
        tokio::fs::File::create(state.file_path(&id)).await?;
        return Err(ApiError::unprocessable(
            "SHA-256 不一致，文件未通过校验，请重新上传",
        ));
    }
    let size = current.size;
    let blob_id = state
        .db
        .call(move |db| {
            let tx = db.transaction()?;
            // Another upload of the same bytes may have finished first; share its blob.
            tx.execute(
                "INSERT OR IGNORE INTO blobs(id, sha256, size) VALUES (?1, ?2, ?3)",
                params![key, hash, size],
            )?;
            let blob_id: String = tx.query_row(
                "SELECT id FROM blobs WHERE sha256 = ?1 AND size = ?2",
                params![hash, size],
                |r| r.get(0),
            )?;
            tx.execute(
                "UPDATE files SET blob_id = ?1 WHERE id = ?2",
                params![blob_id, key],
            )?;
            tx.commit()?;
            Ok(blob_id)
        })
        .await?;
    if blob_id != id {
        state.remove_file(&id).await;
    }
    Ok(Json(upload(&state, id).await?))
}

/// Discard an upload that is not attached to any message.
pub(crate) async fn cancel(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let _guard = state.lock(&id).write().await;
    upload(&state, id.clone()).await?;
    let orphans = state
        .db
        .call(move |db| {
            let tx = db.transaction()?;
            let mut orphans = Vec::new();
            if !db::remove_unused_file(&tx, &id, &mut orphans)? {
                return Err(ApiError::conflict("文件仍被消息引用"));
            }
            tx.commit()?;
            Ok(orphans)
        })
        .await?;
    for id in orphans {
        state.remove_file(&id).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub(crate) struct FileQuery {
    download: Option<u8>,
}

/// Serve the original bytes with Range support. `?download=1` forces a save dialog.
pub(crate) async fn content(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<FileQuery>,
    request: Request<Body>,
) -> Result<Response> {
    let file = upload(&state, id).await?;
    let blob_id = file
        .blob_id
        .ok_or_else(|| ApiError::conflict("文件还未完成校验"))?;
    let mime = file.mime.parse().map_err(ApiError::internal)?;
    let mut response = ServeFile::new_with_mime(state.file_path(&blob_id), &mime)
        .try_call(request)
        .await
        .map_err(ApiError::internal)?
        .map(Body::new);
    let disposition = if query.download == Some(1) {
        "attachment"
    } else {
        "inline"
    };
    let filename = utf8_percent_encode(&file.name, NON_ALPHANUMERIC);
    response.headers_mut().insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&format!("{disposition}; filename*=UTF-8''{filename}"))
            .map_err(ApiError::internal)?,
    );
    Ok(response)
}
