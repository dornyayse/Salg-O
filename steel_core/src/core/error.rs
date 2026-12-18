/// Returned by [`super::Core::apply_change`] when a later change to the same key
/// already exists in the log.  Pass `force = true` to skip the check.
#[derive(Debug)]
pub struct ConflictError {
    /// Timestamp of the pending (unapplied) change being replayed.
    pub pending_ts: String,
    /// Timestamps of all later changes found for the same key.
    pub conflicting_timestamps: Vec<String>,
}

impl std::fmt::Display for ConflictError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "conflict: pending change at {} is superseded by {} later change(s)",
            self.pending_ts,
            self.conflicting_timestamps.len()
        )
    }
}

impl std::error::Error for ConflictError {}
