//! The stores the HTTP layer needs, in one place.
//!
//! Events and organisations share a database and are entangled by design — an event's
//! access rules can point at an organisation — so the routes for both take this as
//! their axum state rather than each carrying a store the other also needs.

use std::sync::Arc;

use steel_core::Core;

use crate::event::EventStore;
use crate::org::OrgStore;
use crate::super_admin::SuperAdmins;
use crate::user::UserStore;

/// Shared application services.
pub struct Services {
    pub events: EventStore,
    pub orgs: OrgStore,
    /// Locally cached identity, populated from verified tokens as they arrive.
    pub users: UserStore,
    /// SI card readouts, synced up from steel_app.
    pub readouts: crate::readout::SiReadoutStore,
    /// The slip each event type prints, held for the whole deployment.
    pub print_templates: crate::print_template::PrintTemplateStore,
    /// Which machine is running each event.
    pub master: crate::master::MasterStore,
    /// Changes waiting for that machine.
    pub queue: crate::change_queue::ChangeQueue,
    /// What the machine running an event has changed, in order, for followers to copy.
    pub log: crate::replication::ReplicationLog,
    /// Who is copying from this machine, and how far each of them has got.
    pub followers: crate::follower::FollowerStore,
    /// How people sign in at the venue, with no internet and no accounts.
    pub venue: crate::venue::VenueStore,
    /// Work too long to hold a browser open for, and how far each of it has got.
    #[cfg(feature = "auth")]
    pub jobs: crate::jobs::JobStore,
    /// This process's own identity, stable for the life of the installation.
    ///
    /// What lets a server recognise its *own* claim. When the live lease names this
    /// instance, this process is the master and writes to it are the authoritative
    /// ones; when it names another, this process refuses race-data writes and points
    /// at the machine that should have them. Without it, steel_app could not write to
    /// its own database while holding the event it is running.
    pub instance_id: String,
    /// Read once at start-up; never mutated at runtime, by design.
    pub super_admins: SuperAdmins,
    /// The cloud's opinion of who administers it, when this process is a steel_app.
    ///
    /// `None` on steel_online, which *is* the deployment and has no one to ask, and on a
    /// venue machine that has not installed one. See [`crate::remote_admin`] for why an
    /// app needs it at all: its environment is whatever the installer left, so
    /// `super_admins` above is nearly always empty on the machine that runs races.
    #[cfg(feature = "auth")]
    pub remote_admins: Option<Arc<crate::remote_admin::RemoteAdmins>>,
    /// The database everything above is built on.
    ///
    /// Kept so the handful of things that are settings of the *machine* rather than of a
    /// race — which deployment it syncs with, so far — can be stored without a store of
    /// their own. `Core` wraps a shared handle, so this is the same database the stores
    /// address rather than a second connection.
    pub core: Core,
    /// Whether this process is the cloud rather than a machine at a venue.
    ///
    /// Almost nothing should ask. The one thing that must is creating an event that is
    /// meant to stay on one machine: in the cloud that is not a local event, it is an
    /// event no machine will ever sync and nobody can reach. steel_online sets it; every
    /// venue machine leaves it false, which is also the right answer for a test.
    pub cloud: bool,
}

/// This process's instance id, from `STEEL_INSTANCE_ID`, else a fresh random one — which a
/// venue machine replaces with the one it keeps ([`Services::keeping_its_identity`]).
fn instance_id_from_env() -> String {
    std::env::var("STEEL_INSTANCE_ID")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string())
}

impl Services {
    /// Builds both stores over the same [`Core`].
    ///
    /// `Core` is cheap to clone (it wraps a shared handle), so the two stores address
    /// the same database and a write through either is visible to the other.
    pub fn new(core: Core) -> Self {
        Self {
            events: EventStore::new(core.clone()),
            orgs: OrgStore::new(core.clone()),
            users: UserStore::new(core.clone()),
            readouts: crate::readout::SiReadoutStore::new(core.clone()),
            print_templates: crate::print_template::PrintTemplateStore::new(core.clone()),
            master: crate::master::MasterStore::new(core.clone()),
            queue: crate::change_queue::ChangeQueue::new(core.clone()),
            log: crate::replication::ReplicationLog::new(core.clone()),
            followers: crate::follower::FollowerStore::new(core.clone()),
            venue: crate::venue::VenueStore::new(core.clone()),
            #[cfg(feature = "auth")]
            jobs: crate::jobs::JobStore::new(core.clone()),
            instance_id: instance_id_from_env(),
            super_admins: SuperAdmins::from_env(),
            core,
            #[cfg(feature = "auth")]
            remote_admins: None,
            cloud: false,
        }
    }

    /// Builds with an explicit administrator set, for tests.
    /// Marks this process as the cloud. See [`Services::cloud`].
    #[must_use]
    pub fn as_cloud(mut self) -> Self {
        self.cloud = true;
        self
    }

    pub fn with_super_admins(core: Core, super_admins: SuperAdmins) -> Self {
        Self {
            events: EventStore::new(core.clone()),
            orgs: OrgStore::new(core.clone()),
            users: UserStore::new(core.clone()),
            readouts: crate::readout::SiReadoutStore::new(core.clone()),
            print_templates: crate::print_template::PrintTemplateStore::new(core.clone()),
            master: crate::master::MasterStore::new(core.clone()),
            queue: crate::change_queue::ChangeQueue::new(core.clone()),
            log: crate::replication::ReplicationLog::new(core.clone()),
            followers: crate::follower::FollowerStore::new(core.clone()),
            venue: crate::venue::VenueStore::new(core.clone()),
            #[cfg(feature = "auth")]
            jobs: crate::jobs::JobStore::new(core.clone()),
            instance_id: instance_id_from_env(),
            super_admins,
            core,
            #[cfg(feature = "auth")]
            remote_admins: None,
            cloud: false,
        }
    }

    /// Builds with a pre-configured [`EventStore`], e.g. one carrying plugins.
    pub fn with_event_store(events: EventStore, core: Core) -> Self {
        Self {
            events,
            orgs: OrgStore::new(core.clone()),
            users: UserStore::new(core.clone()),
            readouts: crate::readout::SiReadoutStore::new(core.clone()),
            print_templates: crate::print_template::PrintTemplateStore::new(core.clone()),
            master: crate::master::MasterStore::new(core.clone()),
            queue: crate::change_queue::ChangeQueue::new(core.clone()),
            log: crate::replication::ReplicationLog::new(core.clone()),
            followers: crate::follower::FollowerStore::new(core.clone()),
            venue: crate::venue::VenueStore::new(core.clone()),
            #[cfg(feature = "auth")]
            jobs: crate::jobs::JobStore::new(core.clone()),
            instance_id: instance_id_from_env(),
            super_admins: SuperAdmins::from_env(),
            core,
            #[cfg(feature = "auth")]
            remote_admins: None,
            cloud: false,
        }
    }

    /// A venue machine's own instance id, kept in its database: the same machine after a
    /// restart, unless `STEEL_INSTANCE_ID` says otherwise.
    ///
    /// The lease names an instance. A laptop that came back from a crash under a new random
    /// id was a stranger to its own claim — following a ghost that would never heartbeat
    /// again, and since a borrow outlives a day of silence, holding the race for nobody until
    /// somebody took it over. Untracked, beside the machine's operator identity.
    /// A storage failure is logged and leaves this run under a fresh id: a machine that cannot
    /// read its own database has bigger problems, and refusing to start would hide them.
    pub async fn keeping_its_identity(mut self) -> Self {
        const NAMESPACE: &str = "machine";
        const KEY: &str = "instance_id";
        if std::env::var("STEEL_INSTANCE_ID").is_ok_and(|s| !s.trim().is_empty()) {
            return self;
        }
        let kept = match self.core.get::<String>(NAMESPACE, KEY).await {
            Ok(Some(kept)) if !kept.trim().is_empty() => Ok(Some(kept)),
            Ok(_) => self.core.set_untracked(NAMESPACE, KEY, &self.instance_id).await.map(|()| None),
            Err(e) => Err(e),
        };
        match kept {
            Ok(Some(kept)) => self.instance_id = kept,
            Ok(None) => {}
            Err(e) => tracing::warn!("could not keep this machine's identity; running under a new one: {e:#}"),
        }
        self
    }

    /// Convenience for the common `Arc<Services>` the routers expect.
    pub fn shared(core: Core) -> Arc<Self> {
        Arc::new(Self::new(core))
    }

    /// As [`Services::shared`], for the cloud. See [`Services::cloud`].
    pub fn shared_cloud(core: Core) -> Arc<Self> {
        Arc::new(Self::new(core).as_cloud())
    }

    /// Installs the cloud's opinion of who administers it. steel_app only.
    #[cfg(feature = "auth")]
    pub fn with_remote_admins(mut self, remote: Arc<crate::remote_admin::RemoteAdmins>) -> Self {
        self.remote_admins = Some(remote);
        self
    }

    /// Whether this caller is a global administrator **here**.
    ///
    /// The one answer to that question, so a route cannot accidentally ask a narrower one:
    /// the locally configured list, or — on a steel_app that has been given somewhere to
    /// ask — the cloud's own administrators.
    ///
    /// A union, deliberately. A machine with `STEEL_SUPER_ADMIN_UIDS` set keeps working
    /// unchanged and offline, and the alternative has a trap in it: the setting that
    /// chooses which cloud to ask is itself administrator-only, so an answer from the
    /// cloud *alone* would let somebody point a machine at a deployment they do not
    /// administer and lose the control that would point it back.
    ///
    /// `token` is the caller's own bearer, forwarded to the cloud so it answers about
    /// them. Absent — which is a machine's own operator rather than a signed-in person —
    /// only the local list can grant anything.
    #[cfg(feature = "auth")]
    pub async fn is_super_admin(
        &self,
        claims: &crate::auth::FirebaseClaims,
        token: Option<&str>,
    ) -> bool {
        if self.super_admins.contains(claims) {
            return true;
        }
        // An API key, or an administrator acting as a club (`crate::acting`).
        if claims.key.is_some() || claims.acting.as_ref().is_some_and(|a| a.club().is_some()) {
            return false;
        }
        let (Some(remote), Some(token)) = (self.remote_admins.as_ref(), token) else {
            return false;
        };
        remote.is_admin(&claims.sub, token).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Switched off and on again, the finish laptop is still the machine the lease names.
    #[tokio::test]
    async fn a_venue_machine_is_the_same_machine_after_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("venue.redb");
        let first = {
            let services = Services::new(Core::open(&path).unwrap()).keeping_its_identity().await;
            services.instance_id.clone()
        };
        let again = Services::new(Core::open(&path).unwrap()).keeping_its_identity().await;
        assert_eq!(again.instance_id, first);

        let elsewhere = tempfile::tempdir().unwrap();
        let other = Services::new(Core::open(elsewhere.path().join("venue.redb")).unwrap())
            .keeping_its_identity()
            .await;
        assert_ne!(other.instance_id, first, "two machines are two machines");
    }
}
