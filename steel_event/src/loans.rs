//! **When a machine held the race**: each spell from taking it to giving it back, kept by the
//! server the lease is held at — the cloud — so the history can draw the race leaving for a
//! laptop and coming home (`steel_ui` `EventHistoryGraph`), which the change log alone cannot
//! say: it records what was written, not where the race was.
//!
//! A spell opens the first time a claim reaches a new epoch — a claim is also the heartbeat,
//! and only a new epoch is a new holder — and closes when the race is released or handed to
//! another machine. One that lapses unnoticed stays open until the next claim closes it.
//! Untracked: this is a record about the race's whereabouts, not a change to the race.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::master::MasterLease;

const LOANS_NAMESPACE: &str = "master_loans";

/// One spell of a machine holding the race.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Loan {
    pub epoch: u64,
    pub instance_id: String,
    pub instance_name: String,
    /// uid of whoever put the machine in charge.
    pub taken_by: String,
    pub taken_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub returned_at: Option<String>,
}

async fn read(core: &steel_core::Core, event_slug: &str) -> Result<Vec<Loan>> {
    Ok(core.get(LOANS_NAMESPACE, event_slug).await?.unwrap_or_default())
}

/// What a claim or a transfer did to the record: whether a spell began, and the spells it
/// closed — a machine taken off the race, or one whose lease lapsed unnoticed.
#[derive(Debug, Clone, Default)]
pub struct Taken {
    pub began: bool,
    pub closed: Vec<Loan>,
}

/// Notes the lease a claim or a transfer left: a new spell when its epoch is new, closing any
/// still open. A renewal of the same epoch changes nothing.
pub async fn taken(core: &steel_core::Core, event_slug: &str, lease: &MasterLease, by: &str) -> Result<Taken> {
    let mut loans = read(core, event_slug).await?;
    if loans.last().is_some_and(|loan| loan.epoch == lease.epoch && loan.instance_id == lease.instance_id) {
        return Ok(Taken::default());
    }
    let now = chrono::Utc::now().to_rfc3339();
    let mut closed = Vec::new();
    for loan in loans.iter_mut().filter(|loan| loan.returned_at.is_none()) {
        loan.returned_at = Some(now.clone());
        closed.push(loan.clone());
    }
    loans.push(Loan {
        epoch: lease.epoch,
        instance_id: lease.instance_id.clone(),
        instance_name: lease.instance_name.clone(),
        taken_by: by.to_owned(),
        taken_at: now,
        returned_at: None,
    });
    core.set_untracked(LOANS_NAMESPACE, event_slug, &loans).await?;
    Ok(Taken { began: true, closed })
}

impl Loan {
    /// How long the machine held the race, in minutes — once it gave it back.
    pub fn minutes(&self) -> Option<f64> {
        let from = chrono::DateTime::parse_from_rfc3339(&self.taken_at).ok()?;
        let to = chrono::DateTime::parse_from_rfc3339(self.returned_at.as_deref()?).ok()?;
        Some((to - from).num_seconds() as f64 / 60.0)
    }
}

/// Closes the open spell: the race came home. The spells it closed.
pub async fn returned(core: &steel_core::Core, event_slug: &str) -> Result<Vec<Loan>> {
    let mut loans = read(core, event_slug).await?;
    let now = chrono::Utc::now().to_rfc3339();
    let mut closed = Vec::new();
    for loan in loans.iter_mut().filter(|loan| loan.returned_at.is_none()) {
        loan.returned_at = Some(now.clone());
        closed.push(loan.clone());
    }
    if !closed.is_empty() {
        core.set_untracked(LOANS_NAMESPACE, event_slug, &loans).await?;
    }
    Ok(closed)
}

/// Every spell, oldest first.
pub async fn list(core: &steel_core::Core, event_slug: &str) -> Result<Vec<Loan>> {
    read(core, event_slug).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lease(epoch: u64, instance: &str) -> MasterLease {
        serde_json::from_value(serde_json::json!({
            "epoch": epoch,
            "instance_id": instance,
            "instance_name": format!("{instance} laptop"),
            "session_id": "s",
            "claimed_by": "zali",
            "claimed_at": "2026-12-02T09:00:00Z",
            "heartbeat_at": "2026-12-02T09:00:00Z",
            "ttl_seconds": 86400,
        }))
        .unwrap()
    }

    /// A claim opens a spell, a heartbeat of the same epoch does not open another, a new
    /// holder closes the first, and giving it back closes the last.
    #[tokio::test]
    async fn a_spell_opens_on_a_new_holder_and_closes_when_the_race_comes_home() {
        let dir = tempfile::tempdir().unwrap();
        let core = steel_core::Core::open(dir.path().join("db.redb")).unwrap();
        taken(&core, "cup", &lease(1, "a"), "zali").await.unwrap();
        taken(&core, "cup", &lease(1, "a"), "zali").await.unwrap();
        assert_eq!(list(&core, "cup").await.unwrap().len(), 1);
        taken(&core, "cup", &lease(2, "b"), "ati").await.unwrap();
        returned(&core, "cup").await.unwrap();
        let loans = list(&core, "cup").await.unwrap();
        assert_eq!(loans.len(), 2);
        assert!(loans.iter().all(|loan| loan.returned_at.is_some()));
        assert_eq!(loans[1].instance_name, "b laptop");
    }
}
