use std::{
    collections::HashSet,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
};

use tokio::sync::{RwLock, watch};

use crate::db::Database;

#[derive(Clone, Debug)]
pub(crate) struct AppState {
    pub(crate) db: Database,
    directory: Arc<PathBuf>,
    /// Pinged after every committed change so SSE streams re-read the events table.
    pub(crate) changes: watch::Sender<()>,
    pub(crate) stopping: watch::Sender<bool>,
    /// Striped per-upload locks: chunk writes share, completion and cancellation exclude.
    locks: Arc<[RwLock<()>]>,
}

impl AppState {
    pub(crate) fn open(directory: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(directory.join("files"))?;
        let db = Database::open(&directory.join("homeclip.sqlite3"))?;
        let state = Self {
            db,
            directory: Arc::new(directory.to_path_buf()),
            changes: watch::channel(()).0,
            stopping: watch::channel(false).0,
            locks: (0..64).map(|_| RwLock::new(())).collect(),
        };
        state.remove_orphan_files()?;
        Ok(state)
    }

    /// IDs come from the database or a freshly generated UUID, never from raw user paths.
    pub(crate) fn file_path(&self, id: &str) -> PathBuf {
        self.directory.join("files").join(id)
    }

    pub(crate) fn lock(&self, id: &str) -> &RwLock<()> {
        let mut hash = DefaultHasher::new();
        id.hash(&mut hash);
        &self.locks[hash.finish() as usize % self.locks.len()]
    }

    /// Delete a file on disk after its database row is gone. Failures are only logged;
    /// the next startup sweep removes anything left behind.
    pub(crate) async fn remove_file(&self, id: &str) {
        match tokio::fs::remove_file(self.file_path(id)).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%error, id, "could not remove file");
            }
            _ => {}
        }
    }

    fn remove_orphan_files(&self) -> anyhow::Result<()> {
        let used: HashSet<String> = self.db.blocking(|db| {
            db.prepare("SELECT id FROM blobs UNION SELECT id FROM files WHERE blob_id IS NULL")?
                .query_map([], |r| r.get(0))?
                .collect()
        })?;
        for entry in std::fs::read_dir(self.directory.join("files"))? {
            let entry = entry?;
            if !used.contains(entry.file_name().to_string_lossy().as_ref()) {
                std::fs::remove_file(entry.path())?;
            }
        }
        Ok(())
    }
}
