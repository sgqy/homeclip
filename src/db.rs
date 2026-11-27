use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::error::{ApiError, Result};

const SCHEMA_VERSION: u32 = 4;

#[derive(Clone, Debug)]
pub(crate) struct Database(Arc<Mutex<Connection>>);

impl Database {
    pub(crate) fn open(path: &Path) -> anyhow::Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(5))?;
        let version: u32 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        anyhow::ensure!(
            version == 0 || version == SCHEMA_VERSION,
            "{} uses an incompatible schema (version {version}); move the data directory away",
            path.display()
        );
        db.execute_batch(include_str!("schema.sql"))?;
        Ok(Self(Arc::new(Mutex::new(db))))
    }

    pub(crate) fn blocking<T>(
        &self,
        operation: impl FnOnce(&mut Connection) -> rusqlite::Result<T>,
    ) -> rusqlite::Result<T> {
        operation(&mut self.0.lock().expect("SQLite connection lock poisoned"))
    }

    /// Runs on the blocking pool; the connection lock never crosses an await.
    pub(crate) async fn call<T, F>(&self, operation: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        let db = self.clone();
        tokio::task::spawn_blocking(move || {
            operation(&mut db.0.lock().expect("SQLite connection lock poisoned"))
        })
        .await?
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct Attachment {
    pub(crate) id: String,
    name: String,
    size: u64,
    mime: String,
    sha256: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct Message {
    id: i64,
    text: String,
    created_at: u64,
    updated_at: u64,
    reply_to: Option<i64>,
    reply_excerpt: Option<String>,
    pub(crate) attachments: Vec<Attachment>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(crate) fn message(db: &Connection, id: i64) -> Result<Message> {
    let mut message = db
        .query_row(
            "SELECT m.id, m.text, m.created_at, m.updated_at, m.reply_to, substr(p.text, 1, 120)
             FROM messages m LEFT JOIN messages p ON p.id = m.reply_to WHERE m.id = ?1",
            [id],
            |r| {
                Ok(Message {
                    id: r.get(0)?,
                    text: r.get(1)?,
                    created_at: r.get(2)?,
                    updated_at: r.get(3)?,
                    reply_to: r.get(4)?,
                    reply_excerpt: r.get(5)?,
                    attachments: Vec::new(),
                })
            },
        )
        .optional()?
        .ok_or_else(ApiError::missing)?;
    message.attachments = db
        .prepare(
            "SELECT f.id, f.name, f.size, f.mime, f.sha256 FROM message_files mf
             JOIN files f ON f.id = mf.file_id WHERE mf.message_id = ?1 ORDER BY mf.rowid",
        )?
        .query_map([id], |r| {
            Ok(Attachment {
                id: r.get(0)?,
                name: r.get(1)?,
                size: r.get(2)?,
                mime: r.get(3)?,
                sha256: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(message)
}

/// Delete a file row that no message references.
/// Returns false if it is still referenced.
///
/// On-disk IDs whose bytes nothing uses any more are pushed to `orphans`;
/// delete them after the transaction commits.
pub(crate) fn remove_unused_file(
    db: &Connection,
    id: &str,
    orphans: &mut Vec<String>,
) -> Result<bool> {
    let blob_id = db
        .query_row(
            "SELECT blob_id FROM files WHERE id = ?1
             AND NOT EXISTS(SELECT 1 FROM message_files WHERE file_id = ?1)",
            [id],
            |r| r.get::<_, Option<String>>(0),
        )
        .optional()?;
    let Some(blob_id) = blob_id else {
        return Ok(false);
    };
    db.execute("DELETE FROM files WHERE id = ?1", [id])?;
    match blob_id {
        None => orphans.push(id.to_owned()),
        Some(blob_id) => {
            let removed = db.execute(
                "DELETE FROM blobs WHERE id = ?1
                 AND NOT EXISTS(SELECT 1 FROM files WHERE blob_id = ?1)",
                [&blob_id],
            )?;
            if removed == 1 {
                orphans.push(blob_id);
            }
        }
    }
    Ok(true)
}

pub(crate) fn record_change(db: &Connection, kind: &str, id: i64) -> Result<()> {
    db.execute(
        "INSERT INTO events(kind, message_id) VALUES (?1, ?2)",
        params![kind, id],
    )?;
    Ok(())
}

pub(crate) fn latest_event(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("SELECT COALESCE(MAX(id), 0) FROM events", [], |r| r.get(0))
}
