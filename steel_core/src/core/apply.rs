use anyhow::Result;
use serde_json::{json, Value};

use crate::change::ChangeEntry;
use super::{
    Core,
    error::ConflictError,
    helpers::{change_rel_key, now_ts, paths_overlap},
};

/// How [`Core::apply_change`] resolves a pending change that conflicts with a later,
/// already-applied change to an overlapping path.
///
/// This is the "a commit arrived from the past" decision: forward-only history with
/// revert commits, but where an entry can be inserted from the past.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution {
    /// Apply only if nothing later conflicts; otherwise return [`ConflictError`].
    /// The safe default — the caller inspects the conflict and re-calls with a choice.
    Abort,
    /// Apply as a *fresh* change stamped at the current time, so it sorts after the
    /// conflicting changes — like cherry-picking the past edit onto the tip of history.
    /// The original pending entry is marked applied and consumed.
    RedateToNow,
    /// Apply in place, keeping the entry's original (past) timestamp. The log will
    /// then show a past-dated entry that overwrote newer data; use with care.
    ForceInPlace,
    /// Do not apply; leave the pending entry untouched.
    Discard,
}

impl Core {
    /// Stage a change that happened in the past or elsewhere, **without applying it**.
    ///
    /// Writes a *pending* [`ChangeEntry`] (no data write, `applied_at = None`) at the
    /// given `timestamp`, which positions it in history for conflict detection. Feed
    /// the returned relative key to [`apply_change`].
    ///
    /// This is the producer side of the offline/sync workflow: pull edits made
    /// elsewhere, stage them with their original timestamps, then apply them.
    #[allow(clippy::too_many_arguments)] // mirrors a change entry's fields
    #[tracing::instrument(level = "debug", skip_all, fields(ns = %namespace, key = %key, method = %method, path = ?path, %timestamp))]
    pub async fn stage_change(
        &self,
        namespace: &str,
        key: &str,
        method: &str,
        path: Option<&str>,
        params: Option<Value>,
        timestamp: &str,
        ctx: Value,
    ) -> Result<String> {
        let rel_key = change_rel_key(key, timestamp);
        let entry = ChangeEntry {
            namespace: namespace.to_owned(),
            key: key.to_owned(),
            method: method.to_owned(),
            path: path.map(str::to_owned),
            timestamp: timestamp.to_owned(),
            context: ctx,
            params,
            prev_value: None,
            applied_at: None,
            applied_context: None,
        };
        self.db.set(&super::helpers::db_key(namespace, &rel_key), &entry).await?;
        tracing::debug!(%rel_key, "staged pending change");
        Ok(rel_key)
    }

    /// Apply a pending change entry, marking it applied.
    ///
    /// `rel_key` is the relative key within the namespace (as returned by
    /// [`stage_change`] or `get_by_prefix`). The data write and the stamping of the
    /// entry (with its `prev_value` captured) are committed in a single atomic batch.
    ///
    /// A conflict is a later, already-applied change whose path overlaps this one's
    /// (an identical later op is treated as an idempotent duplicate, not a conflict).
    /// [`Resolution`] decides what to do; the default ([`Resolution::Abort`]) returns
    /// a downcastable [`ConflictError`].
    #[tracing::instrument(level = "info", skip_all, fields(ns = %namespace, %rel_key, ?resolution))]
    pub async fn apply_change(
        &self,
        namespace: &str,
        rel_key: &str,
        ctx: Value,
        resolution: Resolution,
    ) -> Result<()> {
        let full_key = super::helpers::db_key(namespace, &rel_key);
        let mut entry: ChangeEntry = self
            .db
            .get(&full_key)
            .await?
            .ok_or_else(|| anyhow::anyhow!("change entry not found: {full_key}"))?;

        if let Some(at) = &entry.applied_at {
            anyhow::bail!("change '{full_key}' was already applied at {at}");
        }

        let conflicts = self.find_conflicts(namespace, rel_key, &entry).await?;
        if !conflicts.is_empty() {
            tracing::warn!(
                count = conflicts.len(),
                later = ?conflicts,
                "pending change conflicts with later applied history"
            );
        }
        match resolution {
            Resolution::Discard => {
                tracing::info!("discarded pending change (left unapplied)");
                return Ok(());
            }
            Resolution::Abort if !conflicts.is_empty() => {
                return Err(anyhow::Error::new(ConflictError {
                    pending_ts: entry.timestamp.clone(),
                    conflicting_timestamps: conflicts,
                }));
            }
            _ => {}
        }

        if resolution == Resolution::RedateToNow {
            // Re-apply as a brand-new change at the current time (it sorts after the
            // conflicting changes), then mark the pending entry consumed.
            let ts = now_ts();
            let mut fresh = entry.clone();
            fresh.timestamp = ts.clone();
            fresh.applied_at = Some(ts.clone());
            fresh.applied_context = Some(json!({ "resolution": "redate_to_now", "context": ctx.clone() }));
            let log_key = super::helpers::db_key(namespace, &change_rel_key(&fresh.key, &ts));
            self.commit_entry(fresh, log_key).await?;

            entry.applied_at = Some(now_ts());
            entry.applied_context = Some(json!({ "resolution": "redate_to_now", "context": ctx }));
            self.db.set(&full_key, &entry).await?;
            tracing::info!("applied pending change (redated to now)");
            return Ok(());
        }

        // Abort (no conflict) or ForceInPlace: apply this entry in place, overwriting
        // it with the applied version. The backend captures prev_value as it commits.
        entry.applied_at = Some(now_ts());
        entry.applied_context = Some(ctx);
        self.commit_entry(entry, full_key).await?;
        tracing::info!(forced_over_conflict = !conflicts.is_empty(), "applied pending change in place");
        Ok(())
    }

    /// Returns the key suffixes of later, already-applied changes that conflict with
    /// `entry` (overlapping path, different operation). Empty means safe to apply.
    async fn find_conflicts(
        &self,
        namespace: &str,
        rel_key: &str,
        entry: &ChangeEntry,
    ) -> Result<Vec<String>> {
        let scan_prefix = format!("_change:{}:", entry.key);
        let pending_suffix = rel_key.strip_prefix(&scan_prefix).unwrap_or(rel_key);

        let found: Vec<(String, ChangeEntry)> =
            self.get_by_prefix(namespace, &scan_prefix, "$").await?;

        let mut conflicts = Vec::new();
        for (k, later) in found {
            let suffix = match k.strip_prefix(&scan_prefix) {
                Some(s) => s,
                None => continue,
            };
            // Only changes that come strictly after, and that were actually applied.
            if suffix <= pending_suffix || later.applied_at.is_none() {
                continue;
            }
            // An identical later operation is an idempotent duplicate, not a conflict.
            if later.method == entry.method && later.path == entry.path && later.params == entry.params {
                continue;
            }
            if paths_overlap(entry.path.as_deref(), later.path.as_deref()) {
                tracing::trace!(later = %suffix, later_method = %later.method, later_path = ?later.path, "overlapping later change");
                conflicts.push(suffix.to_owned());
            }
        }
        tracing::debug!(conflicts = conflicts.len(), "conflict scan complete");
        Ok(conflicts)
    }
}
