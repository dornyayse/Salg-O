//! One machine letting another one in.
//!
//! Two steel machines on a venue's network can see each other — that is what the mDNS search
//! finds — and seeing is not being allowed to ask. A machine that wants to talk to another
//! **asks**; somebody standing at the second machine says yes or no; only then does the first
//! get a token its requests are accepted with.
//!
//! It authorises a **machine, not a person**. Who may read a start list and who may write a
//! punch is still decided by the caller's account and their role on the event, exactly as for a
//! browser — a connected machine whose operator has no role on a race still gets nothing from
//! it. This is the outer question: is this laptop one we let talk to us at all. A request
//! carrying no machine identity is an ordinary client and is answered by the rules that always
//! applied; a request that *says* it is a machine has to have been let in.
//!
//! **The exchange** is `pairing`'s shape, for the same reason — what proves who is collecting
//! must not travel until it is being collected:
//!
//! 1. The asking machine makes a random **verifier**, keeps it, and sends its **hash** with its
//!    instance id, name and address. The request carries the token of whoever is signed in
//!    there, so the machine being asked knows a name, not just an address.
//! 2. Somebody at that machine accepts or refuses. Accepting mints a **token** stored against
//!    the hash.
//! 3. The asking machine presents the verifier — which has never been on the network — and
//!    receives the token, which it then sends with every request.
//!
//! Overhearing the request collects nothing; guessing the verifier is guessing 256 bits.
//!
//! **Kept in this machine's own database**, untracked ([`Core::set_untracked`]), like the cloud
//! choice and the local operator identity: it is a fact about *this laptop*, not about any race.
//! It must not be replicated, exported with an event, or arrive in somebody's import — a grant
//! that travelled would be one machine deciding who may talk to another.
//!
//! [`Core::set_untracked`]: steel_core::Core::set_untracked

use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use steel_core::Core;

/// This machine's own things, beside its operator identity.
const NAMESPACE: &str = "machine";
/// One pending request per key, so a second ask from the same machine replaces the first.
const PENDING_PREFIX: &str = "connection_request:";
/// One grant per machine, keyed by its instance id.
const GRANTED_PREFIX: &str = "connection:";

/// How long an unanswered request is worth showing.
///
/// A request nobody answered is somebody who walked away, and a list that keeps them for
/// ever is a list that stops being read. A day, so a request made on Friday evening is still
/// there on Saturday morning — which is exactly when a venue is set up.
pub const PENDING_FOR_HOURS: i64 = 24;

/// How many requests may be waiting at once. See [`Connections::ask`].
///
/// Generous for the thing it describes — nobody sets up a venue with twenty-five laptops —
/// and small enough that a list of them is still something a person can read and answer.
pub const MOST_PENDING: usize = 25;

/// A machine asking to be let in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionRequest {
    /// The asking machine's instance id, which is what a grant is keyed on.
    pub instance_id: String,
    /// What it calls itself — its hostname, which two machines may share.
    pub name: String,
    /// Where it can be reached, as it reported. Shown so somebody can tell two apart.
    pub address: String,
    /// SHA-256 of the verifier, hex. The verifier itself never travels until collection.
    pub verifier_hash: String,
    /// Who was signed in on the asking machine, when somebody was.
    ///
    /// `None` is a machine with nobody signed in — a laptop switched on at a venue with no
    /// uplink, which is a case steel exists for. It is not a lesser request, it is a
    /// **less evidenced** one, and the difference is the whole of why this is an `Option`
    /// rather than a blank string: a screen can only be honest about the two if it can
    /// tell them apart.
    #[serde(default)]
    pub asked_by_uid: Option<String>,
    #[serde(default)]
    pub asked_by_name: Option<String>,
    /// What the person at the other machine typed when there was no account to speak for
    /// them. A **claim**, never a fact — anybody on the network can send any words here.
    #[serde(default)]
    pub called_itself: Option<String>,
    pub asked_at: String,
}

impl ConnectionRequest {
    /// Whether a verified account vouched for this, or it is a machine's own word.
    pub fn is_verified(&self) -> bool {
        self.asked_by_uid.is_some()
    }

    /// The best thing to call whoever is asking, for a log line.
    pub fn who(&self) -> &str {
        self.asked_by_name
            .as_deref()
            .or(self.asked_by_uid.as_deref())
            .or(self.called_itself.as_deref())
            .unwrap_or("someone unnamed")
    }
}

/// A machine that has been let in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Connection {
    pub instance_id: String,
    pub name: String,
    pub address: String,
    /// What its requests must carry. Never leaves this machine except to the holder of the
    /// verifier, once.
    pub token: String,
    /// Who asked, when an account did. `None` is a machine that spoke for itself — see
    /// [`ConnectionRequest::asked_by_uid`].
    #[serde(default)]
    pub asked_by_uid: Option<String>,
    #[serde(default)]
    pub asked_by_name: Option<String>,
    /// What it called itself, when nobody was signed in there. A claim, kept so the list
    /// can go on saying so after the request that carried it is gone.
    #[serde(default)]
    pub called_itself: Option<String>,
    /// Who said yes, here.
    pub accepted_by_uid: String,
    pub accepted_at: String,
    /// When it last presented its token, so a list can say which of these is still in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<String>,
}

/// The grants and the requests waiting to become them.
#[derive(Clone)]
pub struct Connections {
    core: Core,
}

/// A hex SHA-256, which is how a verifier travels.
pub fn hash_of(verifier: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(verifier.as_bytes());
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether two secrets are the same, without saying *where* they stopped matching.
///
/// A comparison that returns as soon as two bytes differ tells anybody who can time it how
/// much of a guess was right, which turns guessing a token from impossible into a few
/// thousand tries. The lengths are public, so only the contents are compared this way.
fn same_secret(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl Connections {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// Record a machine asking to be let in, replacing anything it asked before.
    ///
    /// Keyed by instance id rather than appended, so a machine that asks twice — restarted,
    /// or pressed twice by somebody who saw nothing happen — is one line to answer rather
    /// than a queue of identical ones.
    ///
    /// # Why there is a ceiling
    ///
    /// Asking needs no account, because a machine with nobody signed in is exactly the case
    /// this exists for. That makes it the one route here anybody on the venue's network can
    /// reach, and an instance id is a string the caller chooses — so without a limit, a
    /// script could write rows until the disk was full.
    ///
    /// The limit is not a flat refusal, which would let that same script *block* a real
    /// machine by filling the list first. A request that a verified account vouched for
    /// always gets in, evicting the oldest unvouched one if it has to; an unvouched one is
    /// refused when there is no unvouched room left. So anonymous noise can only ever crowd
    /// out other anonymous noise, and the person at this machine still sees a list they can
    /// work through rather than a wall.
    pub async fn ask(&self, request: ConnectionRequest) -> Result<()> {
        let waiting = self.pending().await?;
        let replacing = waiting.iter().any(|other| other.instance_id == request.instance_id);
        if !replacing && waiting.len() >= MOST_PENDING {
            let oldest_unverified = waiting
                .iter()
                .filter(|other| !other.is_verified())
                .min_by(|a, b| a.asked_at.cmp(&b.asked_at));
            match (request.is_verified(), oldest_unverified) {
                (true, Some(evicted)) => {
                    tracing::warn!(
                        instance = %evicted.instance_id,
                        "dropped an unverified connection request to make room for a signed-in one"
                    );
                    self.refuse(&evicted.instance_id).await?;
                }
                _ => {
                    anyhow::bail!(
                        "this machine already has {MOST_PENDING} connection requests waiting; \
                         answer or clear some before asking again"
                    );
                }
            }
        }

        self.core
            .set_untracked(NAMESPACE, &format!("{PENDING_PREFIX}{}", request.instance_id), &request)
            .await
    }

    /// Every request still waiting, newest first, without the ones nobody answered in time.
    pub async fn pending(&self) -> Result<Vec<ConnectionRequest>> {
        let cutoff = chrono::Utc::now() - chrono::Duration::hours(PENDING_FOR_HOURS);
        let mut out: Vec<ConnectionRequest> = self
            .core
            .get_by_prefix::<ConnectionRequest>(NAMESPACE, PENDING_PREFIX, "$")
            .await?
            .into_iter()
            .map(|(_, request)| request)
            .filter(|request| {
                chrono::DateTime::parse_from_rfc3339(&request.asked_at)
                    .map(|at| at.with_timezone(&chrono::Utc) >= cutoff)
                    .unwrap_or(true)
            })
            .collect();
        out.sort_by(|a, b| b.asked_at.cmp(&a.asked_at));
        Ok(out)
    }

    /// One waiting request.
    pub async fn pending_for(&self, instance_id: &str) -> Result<Option<ConnectionRequest>> {
        self.core
            .get::<ConnectionRequest>(NAMESPACE, &format!("{PENDING_PREFIX}{instance_id}"))
            .await
    }

    /// Say no, and leave nothing behind.
    ///
    /// The asking machine is told nothing: it polls for a token, and never getting one is
    /// the answer. Saying "you were refused" would be a small kindness on a venue network
    /// and a way to enumerate machines anywhere else.
    pub async fn refuse(&self, instance_id: &str) -> Result<()> {
        self.core.delete_untracked(NAMESPACE, &format!("{PENDING_PREFIX}{instance_id}")).await
    }

    /// Say yes: mint the token this machine's requests will carry from now on.
    pub async fn accept(&self, instance_id: &str, accepted_by_uid: &str) -> Result<Connection> {
        let Some(request) = self.pending_for(instance_id).await? else {
            anyhow::bail!("no such connection request");
        };
        // Kept beside the grant, because collection is proved against it and the request it
        // came on is about to stop existing.
        self.keep_hash(instance_id, &request.verifier_hash).await?;
        let connection = Connection {
            instance_id: request.instance_id.clone(),
            name: request.name,
            address: request.address,
            token: uuid::Uuid::new_v4().simple().to_string(),
            asked_by_uid: request.asked_by_uid,
            asked_by_name: request.asked_by_name,
            called_itself: request.called_itself,
            accepted_by_uid: accepted_by_uid.to_owned(),
            accepted_at: chrono::Utc::now().to_rfc3339(),
            last_seen_at: None,
        };
        self.core
            .set_untracked(NAMESPACE, &format!("{GRANTED_PREFIX}{instance_id}"), &connection)
            .await?;
        // The request has become the grant; keeping it would show a machine as both waiting
        // and admitted.
        self.refuse(instance_id).await?;
        Ok(connection)
    }

    /// Every machine that has been let in, most recently accepted first.
    pub async fn granted(&self) -> Result<Vec<Connection>> {
        let mut out: Vec<Connection> = self
            .core
            .get_by_prefix::<Connection>(NAMESPACE, GRANTED_PREFIX, "$")
            .await?
            .into_iter()
            .map(|(_, connection)| connection)
            .collect();
        out.sort_by(|a, b| b.accepted_at.cmp(&a.accepted_at));
        Ok(out)
    }

    /// Take it back. The machine's next request is refused like any stranger's.
    pub async fn remove(&self, instance_id: &str) -> Result<()> {
        self.core.delete_untracked(NAMESPACE, &format!("{GRANTED_PREFIX}{instance_id}")).await
    }

    /// The grant a machine's token belongs to, if it is one this machine let in.
    ///
    /// Both halves are checked: the instance id says which grant to look at, and the token
    /// says whether the caller is the machine it was issued to. An id on its own is public —
    /// it is advertised over mDNS — so it authorises nothing by itself.
    pub async fn admitted(&self, instance_id: &str, token: &str) -> Result<Option<Connection>> {
        let Some(connection) = self
            .core
            .get::<Connection>(NAMESPACE, &format!("{GRANTED_PREFIX}{instance_id}"))
            .await?
        else {
            return Ok(None);
        };
        Ok(same_secret(&connection.token, token).then_some(connection))
    }

    /// Hand the token to whoever holds the verifier — which is only the machine that asked.
    ///
    /// Answering `None` for "not accepted yet" and for "no such request" alike: the asking
    /// machine polls this, and the two are the same thing from where it is standing.
    pub async fn collect(&self, instance_id: &str, verifier: &str) -> Result<Option<String>> {
        let Some(connection) = self
            .core
            .get::<Connection>(NAMESPACE, &format!("{GRANTED_PREFIX}{instance_id}"))
            .await?
        else {
            return Ok(None);
        };
        // The grant does not keep the hash — it keeps the token — so the proof is that the
        // verifier hashes to what the *request* carried. Which means the request's hash has
        // to outlive it; it does, on the grant.
        let Some(request_hash) = self.hash_for(instance_id).await? else {
            return Ok(None);
        };
        Ok(same_secret(&request_hash, &hash_of(verifier)).then_some(connection.token))
    }

    /// The hash a machine's accepted request carried, kept so its token can be collected.
    async fn hash_for(&self, instance_id: &str) -> Result<Option<String>> {
        Ok(self
            .core
            .get::<StoredHash>(NAMESPACE, &format!("{GRANTED_PREFIX}hash:{instance_id}"))
            .await?
            .map(|stored| stored.verifier_hash))
    }

    /// Remember the hash beside the grant, so collection can be proved after the request is
    /// gone.
    async fn keep_hash(&self, instance_id: &str, verifier_hash: &str) -> Result<()> {
        self.core
            .set_untracked(
                NAMESPACE,
                &format!("{GRANTED_PREFIX}hash:{instance_id}"),
                &StoredHash { verifier_hash: verifier_hash.to_owned() },
            )
            .await
    }

    /// Note that a machine used its token, so a list can say which grants are alive.
    pub async fn seen(&self, connection: &Connection) -> Result<()> {
        let mut connection = connection.clone();
        connection.last_seen_at = Some(chrono::Utc::now().to_rfc3339());
        self.core
            .set_untracked(
                NAMESPACE,
                &format!("{GRANTED_PREFIX}{}", connection.instance_id),
                &connection,
            )
            .await
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredHash {
    verifier_hash: String,
}

/// One machine keyed by its instance id, on the asking side.
const OUTGOING_PREFIX: &str = "connection_out:";

/// A machine *this* one has asked to be let into.
///
/// The verifier lives here and only here. That is the whole reason asking is a route on this
/// machine rather than something the page does for itself: a browser holding the secret would
/// mean the secret is in whatever browser happened to press the button, and a machine that
/// was restarted could never collect what it had been granted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outgoing {
    pub instance_id: String,
    pub name: String,
    pub address: String,
    /// Never serialised to a client — see [`OutgoingView`].
    pub verifier: String,
    /// What came back once somebody over there said yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    pub asked_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_at: Option<String>,
}

/// An admitted machine as a screen may see it: everything except the secret.
///
/// The token is what a machine's requests are accepted with, so handing it back on the list
/// route would mean anybody who can read the list can impersonate every machine on it. The
/// screens only ever wanted the name, the address and the dates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectionView {
    pub instance_id: String,
    pub name: String,
    pub address: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_by_uid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_by_name: Option<String>,
    /// What the machine called itself, when nobody was signed in there. A claim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub called_itself: Option<String>,
    /// Whether an account vouched for it when it asked, or it spoke for itself. The screens
    /// draw the two differently, so this is not something they should have to infer.
    pub verified: bool,
    pub accepted_by_uid: String,
    pub accepted_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen_at: Option<String>,
}

impl From<&Connection> for ConnectionView {
    fn from(connection: &Connection) -> Self {
        Self {
            instance_id: connection.instance_id.clone(),
            name: connection.name.clone(),
            address: connection.address.clone(),
            asked_by_uid: connection.asked_by_uid.clone(),
            asked_by_name: connection.asked_by_name.clone(),
            called_itself: connection.called_itself.clone(),
            verified: connection.asked_by_uid.is_some(),
            accepted_by_uid: connection.accepted_by_uid.clone(),
            accepted_at: connection.accepted_at.clone(),
            last_seen_at: connection.last_seen_at.clone(),
        }
    }
}

/// An outgoing connection as a screen may see it: everything except the secret.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OutgoingView {
    pub instance_id: String,
    pub name: String,
    pub address: String,
    /// Whether the other machine has let this one in yet.
    pub accepted: bool,
    pub asked_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_at: Option<String>,
}

impl From<&Outgoing> for OutgoingView {
    fn from(outgoing: &Outgoing) -> Self {
        Self {
            instance_id: outgoing.instance_id.clone(),
            name: outgoing.name.clone(),
            address: outgoing.address.clone(),
            accepted: outgoing.token.is_some(),
            asked_at: outgoing.asked_at.clone(),
            accepted_at: outgoing.accepted_at.clone(),
        }
    }
}

impl Connections {
    /// Remember that this machine has asked to be let into another one.
    pub async fn asked(&self, outgoing: &Outgoing) -> Result<()> {
        self.core
            .set_untracked(
                NAMESPACE,
                &format!("{OUTGOING_PREFIX}{}", outgoing.instance_id),
                outgoing,
            )
            .await
    }

    /// One of them, secret included, for the code that has to present it.
    pub async fn outgoing_for(&self, instance_id: &str) -> Result<Option<Outgoing>> {
        self.core.get::<Outgoing>(NAMESPACE, &format!("{OUTGOING_PREFIX}{instance_id}")).await
    }

    /// Every machine this one has asked, newest first.
    pub async fn outgoing(&self) -> Result<Vec<Outgoing>> {
        let mut out: Vec<Outgoing> = self
            .core
            .get_by_prefix::<Outgoing>(NAMESPACE, OUTGOING_PREFIX, "$")
            .await?
            .into_iter()
            .map(|(_, outgoing)| outgoing)
            .collect();
        out.sort_by(|a, b| b.asked_at.cmp(&a.asked_at));
        Ok(out)
    }

    /// Stop asking, and forget what was granted.
    pub async fn forget_outgoing(&self, instance_id: &str) -> Result<()> {
        self.core.delete_untracked(NAMESPACE, &format!("{OUTGOING_PREFIX}{instance_id}")).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store() -> (Connections, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path().join("machine.redb")).unwrap();
        (Connections::new(core), dir)
    }

    fn asking(instance: &str, verifier: &str) -> ConnectionRequest {
        ConnectionRequest {
            instance_id: instance.to_owned(),
            name: "steel-laptop".to_owned(),
            address: "http://192.168.1.11:1421".to_owned(),
            verifier_hash: hash_of(verifier),
            asked_by_uid: Some("alice".to_owned()),
            asked_by_name: Some("Alice".to_owned()),
            called_itself: None,
            asked_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// The same ask from a machine with nobody signed in: a typed name and nothing else.
    fn unvouched(instance: &str, verifier: &str, called: &str) -> ConnectionRequest {
        ConnectionRequest {
            asked_by_uid: None,
            asked_by_name: None,
            called_itself: Some(called.to_owned()),
            ..asking(instance, verifier)
        }
    }

    #[tokio::test]
    async fn a_machine_nobody_answered_for_is_not_admitted() {
        let (store, _dir) = store().await;
        store.ask(asking("laptop-b", "s3cret")).await.unwrap();
        assert_eq!(store.pending().await.unwrap().len(), 1);
        // Waiting is not being let in.
        assert!(store.admitted("laptop-b", "anything").await.unwrap().is_none());
        assert!(store.granted().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn accepting_admits_it_and_only_with_its_own_token() {
        let (store, _dir) = store().await;
        store.ask(asking("laptop-b", "s3cret")).await.unwrap();
        let granted = store.accept("laptop-b", "owner-uid").await.unwrap();

        assert!(store.admitted("laptop-b", &granted.token).await.unwrap().is_some());
        // The instance id is advertised over mDNS, so on its own it is worth nothing.
        assert!(store.admitted("laptop-b", "").await.unwrap().is_none());
        assert!(store.admitted("laptop-b", "guessed").await.unwrap().is_none());
        // And a token is not a skeleton key for a machine that was never let in.
        assert!(store.admitted("laptop-c", &granted.token).await.unwrap().is_none());
        // It has stopped waiting and started being admitted.
        assert!(store.pending().await.unwrap().is_empty());
        assert_eq!(store.granted().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn only_the_machine_that_asked_can_collect_the_token() {
        let (store, _dir) = store().await;
        store.ask(asking("laptop-b", "s3cret")).await.unwrap();
        let granted = store.accept("laptop-b", "owner-uid").await.unwrap();

        assert_eq!(store.collect("laptop-b", "s3cret").await.unwrap(), Some(granted.token));
        // Somebody who overheard the request has the hash, not the verifier.
        assert_eq!(store.collect("laptop-b", &hash_of("s3cret")).await.unwrap(), None);
        assert_eq!(store.collect("laptop-b", "wrong").await.unwrap(), None);
    }

    #[tokio::test]
    async fn nothing_is_collectable_before_somebody_says_yes() {
        let (store, _dir) = store().await;
        store.ask(asking("laptop-b", "s3cret")).await.unwrap();
        // The right verifier, and still nothing: there is no grant to collect.
        assert_eq!(store.collect("laptop-b", "s3cret").await.unwrap(), None);
    }

    #[tokio::test]
    async fn refusing_leaves_nothing_behind() {
        let (store, _dir) = store().await;
        store.ask(asking("laptop-b", "s3cret")).await.unwrap();
        store.refuse("laptop-b").await.unwrap();
        assert!(store.pending().await.unwrap().is_empty());
        assert!(store.granted().await.unwrap().is_empty());
        assert_eq!(store.collect("laptop-b", "s3cret").await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_grant_can_be_taken_back() {
        let (store, _dir) = store().await;
        store.ask(asking("laptop-b", "s3cret")).await.unwrap();
        let granted = store.accept("laptop-b", "owner-uid").await.unwrap();
        assert!(store.admitted("laptop-b", &granted.token).await.unwrap().is_some());

        store.remove("laptop-b").await.unwrap();
        assert!(store.granted().await.unwrap().is_empty());
        // The token it still holds is worth nothing from the next request onwards.
        assert!(store.admitted("laptop-b", &granted.token).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn asking_twice_is_one_request_to_answer() {
        let (store, _dir) = store().await;
        store.ask(asking("laptop-b", "first")).await.unwrap();
        store.ask(asking("laptop-b", "second")).await.unwrap();
        let pending = store.pending().await.unwrap();
        assert_eq!(pending.len(), 1, "one machine, one line to answer");
        // And it is the *latest* ask that counts, since that is the verifier it kept.
        assert_eq!(pending[0].verifier_hash, hash_of("second"));
    }

    #[tokio::test]
    async fn a_machine_with_nobody_signed_in_can_still_ask() {
        // The case this exists for: a laptop switched on in a wood, no uplink, so no way to
        // sign anybody in. It asks with the name somebody typed, and that is a claim.
        let (store, _dir) = store().await;
        store.ask(unvouched("laptop-b", "s3cret", "Finish tent")).await.unwrap();

        let waiting = store.pending().await.unwrap();
        assert_eq!(waiting.len(), 1);
        assert!(!waiting[0].is_verified(), "nobody vouched for it");
        assert_eq!(waiting[0].called_itself.as_deref(), Some("Finish tent"));
        assert_eq!(waiting[0].who(), "Finish tent");

        // Accepting works the same way, and the grant goes on remembering which it was.
        let granted = store.accept("laptop-b", "owner-uid").await.unwrap();
        assert_eq!(granted.asked_by_uid, None);
        assert_eq!(granted.called_itself.as_deref(), Some("Finish tent"));
        assert_eq!(store.collect("laptop-b", "s3cret").await.unwrap(), Some(granted.token));
    }

    #[tokio::test]
    async fn anonymous_asking_cannot_fill_the_list() {
        // Asking needs no account, so this is the one route anybody on the venue's network
        // can reach — and an instance id is a string the caller chooses.
        let (store, _dir) = store().await;
        for n in 0..MOST_PENDING {
            store.ask(unvouched(&format!("flood-{n}"), "s", "noise")).await.unwrap();
        }
        assert_eq!(store.pending().await.unwrap().len(), MOST_PENDING);

        // One more unvouched one is refused rather than written.
        assert!(store.ask(unvouched("flood-extra", "s", "noise")).await.is_err());
        assert_eq!(store.pending().await.unwrap().len(), MOST_PENDING);

        // And a machine somebody is signed in on still gets through, because the flood can
        // only crowd out its own kind.
        store.ask(asking("real-laptop", "s3cret")).await.unwrap();
        let waiting = store.pending().await.unwrap();
        assert_eq!(waiting.len(), MOST_PENDING);
        assert!(waiting.iter().any(|r| r.instance_id == "real-laptop"));
    }

    #[tokio::test]
    async fn asking_again_from_the_same_machine_is_never_refused_by_the_ceiling() {
        // A machine that presses twice must not be told the list is full by its own first
        // press — it is replacing a row, not adding one.
        let (store, _dir) = store().await;
        for n in 0..MOST_PENDING {
            store.ask(unvouched(&format!("flood-{n}"), "s", "noise")).await.unwrap();
        }
        store.ask(unvouched("flood-0", "second", "noise")).await.unwrap();
        assert_eq!(store.pending().await.unwrap().len(), MOST_PENDING);
    }

    #[tokio::test]
    async fn a_request_nobody_answered_for_a_day_stops_being_shown() {
        let (store, _dir) = store().await;
        let mut stale = asking("laptop-b", "s3cret");
        stale.asked_at =
            (chrono::Utc::now() - chrono::Duration::hours(PENDING_FOR_HOURS + 1)).to_rfc3339();
        store.ask(stale).await.unwrap();
        assert!(store.pending().await.unwrap().is_empty());
    }
}
