use steel_db::Database;

mod apply;
mod error;
pub(crate) mod helpers;

pub use helpers::now_ts;
mod read_ops;
mod revert;
mod write_ops;

pub use apply::Resolution;
pub use error::ConflictError;

/// Cloning shares the underlying [`Database`] handle, so two `Core`s built from one
/// clone read and write the same data.
#[derive(Clone)]
pub struct Core {
    pub(crate) db: Database,
    /// The namespace of every tracked write, as it commits — see [`Core::changes`].
    changed: tokio::sync::broadcast::Sender<std::sync::Arc<str>>,
}

/// How many announcements a slow listener may fall behind by before it is told it missed
/// some (`RecvError::Lagged`) — which, for "something changed", means "ask again".
const CHANGED_BACKLOG: usize = 1024;

impl Core {
    fn with_db(db: Database) -> Self {
        Self { db, changed: tokio::sync::broadcast::channel(CHANGED_BACKLOG).0 }
    }

    /// **Every tracked write's namespace, as it commits** — in this process only.
    ///
    /// For a page that wants to know the moment a race's data changed (`steel_event::live`)
    /// rather than ask on a timer. Announced after the write is committed, never before, so a
    /// listener that reads straight away reads the new value. Nothing is said about *what*
    /// changed: a listener reads again, through the same rules it always reads through.
    /// Another process's writes are not here; carrying them is the listener's business.
    pub fn changes(&self) -> tokio::sync::broadcast::Receiver<std::sync::Arc<str>> {
        self.changed.subscribe()
    }

    /// Tells [`changes`](Self::changes) listeners a namespace was written. Tracked writes do
    /// this themselves; an untracked write somebody listens for calls it after committing.
    pub fn announce(&self, namespace: &str) {
        // Nobody listening is the ordinary case, and not an error.
        let _ = self.changed.send(std::sync::Arc::from(namespace));
    }
}

#[cfg(feature = "local")]
impl Core {
    pub fn open(path: impl AsRef<std::path::Path>) -> anyhow::Result<Self> {
        Ok(Self::with_db(Database::open(path)?))
    }
}

#[cfg(feature = "online")]
impl Core {
    pub async fn connect(url: &str) -> anyhow::Result<Self> {
        tracing::info!("connecting to Redis");
        Ok(Self::with_db(Database::connect(url).await?))
    }
}

#[cfg(test)]
mod tests;
