use anyhow::Result;

use crate::change::ChangeEntry;
use super::Core;

impl Core {
    /// Create a new tracked change that undoes a previously applied change.
    ///
    /// Every change entry records `prev_value` — the value at the operation's path
    /// *before* the mutation — so reverting is a single uniform rule regardless of
    /// the original method:
    ///
    /// - `prev_value` present → restore it at the path (`set` / `set_path`)
    /// - `prev_value` absent  → the change created the path, so remove it (`delete` /
    ///   `delete_path`)
    ///
    /// Because it restores an explicit snapshot rather than algebraically inverting
    /// the op, the revert is correct even if other paths of the document changed in
    /// the meantime. The revert is itself a tracked change, so reverting it again
    /// redoes the original (undo/redo chains work naturally).
    ///
    /// Returns an error if the entry does not exist or has not been applied.
    #[tracing::instrument(level = "info", skip_all, fields(ns = %namespace, %change_rel_key))]
    pub async fn revert(
        &self,
        namespace: &str,
        change_rel_key: &str,
        ctx: serde_json::Value,
    ) -> Result<()> {
        let full_key = super::helpers::db_key(namespace, change_rel_key);
        let entry: ChangeEntry = self
            .db
            .get(&full_key)
            .await?
            .ok_or_else(|| anyhow::anyhow!("change entry not found: {full_key}"))?;

        if entry.applied_at.is_none() {
            anyhow::bail!(
                "change '{full_key}' has not been applied yet; only applied changes can be reverted"
            );
        }

        tracing::info!(
            key = %entry.key,
            method = %entry.method,
            path = ?entry.path,
            restores = entry.prev_value.is_some(),
            "reverting change"
        );

        match (entry.path.as_deref(), entry.prev_value) {
            (None, Some(prev)) => self.set(namespace, &entry.key, &prev, ctx).await,
            (None, None) => self.delete(namespace, &entry.key, ctx).await,
            (Some(path), Some(prev)) => self.set_path(namespace, &entry.key, path, &prev, ctx).await,
            (Some(path), None) => self.delete_path(namespace, &entry.key, path, ctx).await,
        }
    }
}
