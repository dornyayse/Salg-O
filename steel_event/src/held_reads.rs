//! Card reads a borrower took while it could not write them, kept until whoever writes the race
//! has them.
//!
//! While the race changes hands nobody writes it, and a station does not stop: a runner reads
//! out during the seconds a give-back takes. Refusing the read left it only on the card, since
//! a station page does not post a refused read again. So the borrower keeps it here, and the
//! agent hands it on — in the give-back's last push, into its own copy once it is borrowing, or
//! to the cloud's queue once the race is somebody else's. The same holds after the race went
//! back from this machine, for a read a page still sends here. `docs/RACE_DAY_SYNC.md`,
//! *Changing hands*.

use anyhow::Result;

use crate::audit::Actor;
use crate::master::{LeasePhase, MasterLease};
use crate::readout::SiReadout;
use crate::services::Services;

fn namespace(event_slug: &str) -> String {
    format!("{event_slug}:held_reads")
}

/// Whether a card read for this event, offered to this machine now, is held rather than
/// written: the race is ours and changing hands, or it was ours and has gone back.
pub async fn should_hold(services: &Services, event: &crate::event::Event) -> Result<bool> {
    if services.cloud || event.local_only {
        return Ok(false);
    }
    let Some(lease) = services.master.get(&event.slug).await? else {
        return Ok(false);
    };
    Ok(lease.instance_id == services.instance_id && (changing_hands(&lease) || lease.released_at.is_some()))
}

fn changing_hands(lease: &MasterLease) -> bool {
    lease.released_at.is_none() && lease.is_live() && lease.phase != LeasePhase::Borrowed
}

/// Keeps reads, filed under the round the finish is on now — the round they were read in.
pub async fn hold(
    services: &Services,
    event: &crate::event::Event,
    readouts: &[SiReadout],
    actor: &Actor,
) -> Result<()> {
    let core = services.events.core();
    for readout in readouts {
        let mut readout = readout.clone();
        crate::replication::stamp_round(event, &mut readout);
        core.set(&namespace(&event.slug), &readout.id, &readout, actor.context("hold_card_read"))
            .await?;
    }
    Ok(())
}

/// Everything held for this event.
pub async fn held(services: &Services, event_slug: &str) -> Result<Vec<SiReadout>> {
    let mut out: Vec<SiReadout> = services
        .events
        .core()
        .get_by_prefix::<SiReadout>(&namespace(event_slug), "", "$")
        .await?
        .into_iter()
        .map(|(_, r)| r)
        .collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// Forgets reads once something that writes the race has them.
pub async fn forget(services: &Services, event_slug: &str, readouts: &[SiReadout]) -> Result<()> {
    let core = services.events.core();
    for readout in readouts {
        core.delete(&namespace(event_slug), &readout.id, Actor::system().context("forget_held_card_read"))
            .await?;
    }
    Ok(())
}

/// The id a batch of held reads is queued under: the same reads, offered again after a lost
/// answer, are the same change.
pub fn intent_id(readouts: &[SiReadout]) -> String {
    use sha2::Digest;
    let mut hash = sha2::Sha256::new();
    for readout in readouts {
        hash.update(readout.id.as_bytes());
        hash.update([0]);
    }
    let digest = hash.finalize();
    format!("held-{}", digest.iter().take(12).map(|b| format!("{b:02x}")).collect::<String>())
}
