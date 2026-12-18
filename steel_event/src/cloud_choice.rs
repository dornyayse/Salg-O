//! Which steel_online this machine syncs with.
//!
//! There has only ever been one answer to that — `STEEL_CLOUD_URL`, read from the
//! environment at the four places that needed it. That is right for a venue machine set
//! up once and driven to a race, and wrong for the machine the software is *developed*
//! on, which has to point at a test deployment on Tuesday and at production on Saturday.
//! Editing an environment variable means quitting the app, and on Windows it means the
//! system settings dialog, so in practice the answer was "whatever it was installed with".
//!
//! So the value is now resolved through here: a **stored choice** if one has been made,
//! and the environment otherwise. Three properties are worth stating because each was a
//! deliberate decision.
//!
//! **The environment stays the default, not a fallback nobody reaches.** A machine that
//! has never been switched behaves exactly as before, and a deployment that sets the
//! variable gets what it set. Choosing is an *override*, and it can be cleared back to
//! the environment rather than only replaced.
//!
//! **The choice is process-wide, not passed around.** The four readers are in unrelated
//! modules — the sync loop, joining an event, a handover, and `/api/version` — reached by
//! paths that share no state. Threading a parameter through all of them to change one
//! setting would be a large change to the shape of the code for a small change in what it
//! does; a `RwLock` read on a path that is about to make an HTTP request costs nothing.
//!
//! **It is stored by the caller, not here.** This module knows the current answer and
//! nothing about databases: steel_app loads the stored value at start-up and hands it in,
//! and writes it back when it changes. That keeps the crate's one piece of mutable global
//! state free of I/O, and it is why `steel_venue` and steel_online — which never call
//! [`choose`] — cannot be switched at all.

use std::sync::RwLock;

/// Where the answer came from, so a screen can say whether it is a choice or the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudSource {
    /// Somebody chose it on this machine.
    Stored,
    /// `STEEL_CLOUD_URL`, as it has always been.
    Environment,
    /// No cloud at all: this machine keeps to itself.
    None,
}

/// Whether a deployment holds real races or is somewhere to practise.
///
/// The distinction people actually need, under the two words they use for it. A label like
/// "Development" carries it for whoever named it and for nobody else — somebody handed a
/// laptop at a venue reads "Development" as a version number, and the machine looks exactly
/// the same either way. So it is a field rather than a naming convention, and the interface
/// shows it wherever the deployment is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloudKind {
    /// Real races, real competitors, results somebody will read out.
    Real,
    /// A place to practise. Nothing here is anybody's Saturday.
    Test,
}

impl CloudKind {
    /// The safer assumption when nothing says.
    ///
    /// **Real**, and the asymmetry is the whole reason to have a default at all. Calling a
    /// test deployment "Real" costs somebody a moment of confusion about where their
    /// practice event went. Calling a real one "Test" invites somebody to experiment on
    /// Saturday's race. Only one of those is recoverable.
    pub const fn unstated() -> Self {
        Self::Real
    }
}

/// One deployment somebody can point this machine at.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CloudChoice {
    pub label: String,
    pub url: String,
    /// Real or test. Absent in an older machine's answer, which is why the frontend treats
    /// a missing value as [`CloudKind::unstated`] rather than as "unknown".
    #[serde(default = "CloudKind::unstated")]
    pub kind: CloudKind,
}

/// The deployments offered when nothing else is configured.
///
/// Hard-coded rather than discovered, because there is nothing to discover them from: a
/// list of a project's own environments is not something a machine can be told by a
/// server it has not chosen yet. `STEEL_CLOUD_CHOICES` replaces them where a different
/// set is wanted.
const BUILT_IN: &[(&str, &str, CloudKind)] = &[
    ("Production", "https://salg-o.hu", CloudKind::Real),
    ("Development", "https://steel.meshons.hu", CloudKind::Test),
];

/// The chosen override, or `None` to defer to the environment.
static CHOSEN: RwLock<Option<String>> = RwLock::new(None);

/// Whether this machine has been told to keep off the network entirely.
///
/// Separate from having no cloud configured, though [`resolved`] deliberately answers the
/// same `None` for both: everything downstream already knows how to be a machine with no
/// cloud — the sync loop stands down, `join` has nowhere to fetch from, `/api/version`
/// reports none — and giving them a second way to be offline would be a second set of
/// paths to get wrong. What the two states differ in is what the *operator* is told, so
/// only the screens distinguish them, through [`is_offline`].
static OFFLINE: RwLock<bool> = RwLock::new(false);

/// Trims a URL to the form everything downstream expects, or `None` if it is not one.
///
/// A trailing slash is removed because every caller appends a path beginning with one,
/// and `https://host//api/events` is a 404 on some proxies and fine on others — which is
/// the worst kind of difference to discover at a venue.
///
/// A deployment's **former address is read as its current one** ([`RENAMED`]), so a machine
/// that chose production before it moved shows production, not an unknown server.
pub fn normalise(url: &str) -> Option<String> {
    let url = url.trim().trim_end_matches('/').trim();
    if url.is_empty() {
        return None;
    }
    let url = RENAMED
        .iter()
        .find(|(old, _)| url.eq_ignore_ascii_case(old))
        .map_or(url, |(_, new)| new);
    Some(url.to_owned())
}

/// Deployments that moved, from the old address to the new. A machine reading the old one
/// switches to the new, and the deployment sends whoever still asks at the old one on
/// ([`moved_to`]).
const RENAMED: &[(&str, &str)] = &[("https://steel.dornyayse.hu", "https://salg-o.hu")];

/// Where the deployment that answered as `host` lives now, when it moved: its new origin.
/// `host` is a request's `Host`, with or without a port.
pub fn moved_to(host: &str) -> Option<&'static str> {
    let name = host.split(':').next().unwrap_or_default();
    RENAMED.iter().find(|(old, _)| old.strip_prefix("https://").is_some_and(|was| was.eq_ignore_ascii_case(name))).map(|(_, new)| *new)
}

/// The cloud this machine syncs with, or `None` when it keeps to itself.
///
/// **The single reader.** Everything that used to call `std::env::var("STEEL_CLOUD_URL")`
/// calls this instead, so a switch reaches all of them at once and none can be left
/// behind on the old deployment — which would be a machine pushing a race to one server
/// and reading the lease from another.
pub fn resolved() -> Option<String> {
    if is_offline() {
        return None;
    }
    configured()
}

/// The deployment this machine *would* use, ignoring whether it is offline.
///
/// What a screen needs to say "offline; it would sync with production", and what turning
/// the network back on will resolve to. Nothing that talks to a cloud should call this —
/// that is [`resolved`], which is the one that honours the switch.
pub fn configured() -> Option<String> {
    if let Some(chosen) = CHOSEN.read().ok().and_then(|c| c.clone()) {
        return Some(chosen);
    }
    from_environment()
}

/// Whether this machine has been switched off the network.
pub fn is_offline() -> bool {
    OFFLINE.read().map(|o| *o).unwrap_or(false)
}

/// Switches the machine on or off the network. Persisting it is the caller's business.
pub fn set_offline(offline: bool) {
    if let Ok(mut current) = OFFLINE.write() {
        *current = offline;
    }
}

/// `STEEL_CLOUD_URL`, normalised — or, where it is unset, the default this build was given
/// ([`set_default`]).
pub fn from_environment() -> Option<String> {
    std::env::var("STEEL_CLOUD_URL")
        .ok()
        .as_deref()
        .and_then(normalise)
        .or_else(|| DEFAULT.read().ok().and_then(|d| d.clone()))
}

/// What a machine with no `STEEL_CLOUD_URL` syncs with until somebody chooses otherwise.
static DEFAULT: RwLock<Option<String>> = RwLock::new(None);

/// Sets the deployment a machine with no environment starts on.
///
/// steel_app gives it the first real deployment, on the phone (an APK has no environment to
/// put `STEEL_CLOUD_URL` in) and on the desktop alike: without it a fresh install synced with
/// nothing and showed no deployment chosen. The default is an answer like the environment's,
/// so choosing over it and clearing back to it behave the same way.
pub fn set_default(url: Option<String>) {
    if let Ok(mut current) = DEFAULT.write() {
        *current = url.as_deref().and_then(normalise);
    }
}

/// The first real deployment on offer: what a machine with nothing configured should mean.
pub fn first_real() -> Option<String> {
    choices()
        .into_iter()
        .find(|c| c.kind == CloudKind::Real)
        .map(|c| c.url)
}

/// The override in force, if somebody has made a choice on this machine.
pub fn chosen() -> Option<String> {
    CHOSEN.read().ok().and_then(|c| c.clone())
}

/// Where the current answer comes from.
pub fn source() -> CloudSource {
    if is_offline() {
        return CloudSource::None;
    }
    if chosen().is_some() {
        CloudSource::Stored
    } else if from_environment().is_some() {
        CloudSource::Environment
    } else {
        CloudSource::None
    }
}

/// Sets the override, or clears it back to the environment with `None`.
///
/// Persisting it is the caller's business; this only changes what the running process
/// answers. A poisoned lock is ignored rather than panicked on — the setting is not worth
/// taking a race day down for, and the machine keeps working on whatever it had.
pub fn choose(url: Option<String>) {
    let normalised = url.as_deref().and_then(normalise);
    if let Ok(mut chosen) = CHOSEN.write() {
        *chosen = normalised;
    }
}

/// The deployments on offer: `STEEL_CLOUD_CHOICES` if set, else the built-in pair.
///
/// The format is `Label=url` separated by commas, which is readable in a service file and
/// needs no quoting for the URLs it will hold. An entry may end `|test` or `|real` to say
/// which it is; a pipe cannot appear in a URL, so nothing that was already valid changes
/// meaning. Saying nothing means [`CloudKind::unstated`] — see there for why that is `Real`.
///
/// A malformed entry is skipped rather than failing the list, because the alternative is a
/// machine with no choices at all over a stray comma.
pub fn choices() -> Vec<CloudChoice> {
    let configured = std::env::var("STEEL_CLOUD_CHOICES").unwrap_or_default();
    let parsed: Vec<CloudChoice> = configured
        .split(',')
        .filter_map(|entry| {
            let (label, rest) = entry.split_once('=')?;
            let label = label.trim();
            let (rest, kind) = match rest.rsplit_once('|') {
                Some((url, marker)) => match marker.trim().to_ascii_lowercase().as_str() {
                    "test" => (url, CloudKind::Test),
                    "real" => (url, CloudKind::Real),
                    // Not a marker, so it was part of whatever was written. Left alone and
                    // handed to `normalise`, which is the thing that decides what a URL is.
                    _ => (rest, CloudKind::unstated()),
                },
                None => (rest, CloudKind::unstated()),
            };
            let url = normalise(rest)?;
            (!label.is_empty()).then(|| CloudChoice {
                label: label.to_owned(),
                url,
                kind,
            })
        })
        .collect();
    if !parsed.is_empty() {
        return parsed;
    }
    BUILT_IN
        .iter()
        .map(|(label, url, kind)| CloudChoice {
            label: (*label).to_owned(),
            url: (*url).to_owned(),
            kind: *kind,
        })
        .collect()
}

/// What this server says *it* is, from `STEEL_DEPLOYMENT_KIND`.
///
/// For steel_online, which has no cloud to point at and is therefore the one server that
/// cannot answer the question the way a machine does. Without this a browser on the test
/// deployment — the surface where somebody is most likely to be confused about which one
/// they are looking at — would be the only place with no badge.
///
/// Unset means unstated, and unstated renders nothing rather than "Real": a deployment
/// nobody marked is a deployment nobody has told us about, and [`CloudKind::unstated`]'s
/// reasoning applies to a *listed choice*, where somebody at least wrote the entry.
pub fn own_kind() -> Option<CloudKind> {
    match std::env::var("STEEL_DEPLOYMENT_KIND")
        .ok()?
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "test" => Some(CloudKind::Test),
        "real" => Some(CloudKind::Real),
        _ => None,
    }
}

/// What kind of deployment `url` is, according to the offered list.
///
/// `None` when it is not one of them — which is an address from `STEEL_CLOUD_URL` on a
/// machine whose list does not mention it. Reported honestly rather than guessed at: a
/// badge that says "Real" because nothing said otherwise is the one mistake this is here
/// to prevent.
pub fn kind_of(url: &str) -> Option<CloudKind> {
    let url = normalise(url)?;
    choices().into_iter().find(|c| c.url == url).map(|c| c.kind)
}

/// The lock every test that touches this module's state must hold.
///
/// `choose` and `STEEL_CLOUD_URL` are process-wide, so two tests running at once read each
/// other's setting. It lives here rather than in each test module because it once did not:
/// `cloud_choice_http` had a lock of its own and `remote_admin` had none, reasoning that
/// the others held theirs — which is no protection at all, since a lock stops nothing that
/// does not take it. `remote_admin`'s `remove_var` landed in the middle of a
/// `cloud_choice_http` test, whose deployment then resolved to nothing:
///
///     assertion `left == right` failed
///       left: Null
///      right: "https://from-env.example"
///
/// It failed in CI and passed every time it was run on its own, because running one test
/// module alone is exactly the case the missing lock does not break.
#[cfg(test)]
pub(crate) static SERIALISE: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_beats_the_environment_and_clearing_gives_it_back() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: the guard above is what keeps this the only thread touching the
        // environment; the whole point of the test is the interaction between the two.
        unsafe { std::env::set_var("STEEL_CLOUD_URL", "https://from-env.example/") };
        choose(None);

        assert_eq!(resolved().as_deref(), Some("https://from-env.example"));
        assert_eq!(source(), CloudSource::Environment);

        choose(Some("https://chosen.example/".to_owned()));
        assert_eq!(resolved().as_deref(), Some("https://chosen.example"));
        assert_eq!(source(), CloudSource::Stored);

        choose(None);
        assert_eq!(resolved().as_deref(), Some("https://from-env.example"));

        unsafe { std::env::remove_var("STEEL_CLOUD_URL") };
        assert_eq!(resolved(), None);
        assert_eq!(source(), CloudSource::None);
    }

    /// **A phone starts on production and can be switched off it.** It has no environment, so
    /// its default stands in for one: chosen over, and cleared back to.
    #[test]
    fn a_machine_with_no_environment_starts_on_its_default_and_can_be_switched() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: serialised by the guard above, like every test here touching the environment.
        unsafe { std::env::remove_var("STEEL_CLOUD_URL") };
        unsafe { std::env::remove_var("STEEL_CLOUD_CHOICES") };
        choose(None);
        set_default(first_real());

        assert_eq!(resolved().as_deref(), Some("https://salg-o.hu"));
        assert_eq!(source(), CloudSource::Environment);

        choose(Some("https://steel.meshons.hu".to_owned()));
        assert_eq!(resolved().as_deref(), Some("https://steel.meshons.hu"));
        assert_eq!(source(), CloudSource::Stored);

        choose(None);
        assert_eq!(resolved().as_deref(), Some("https://salg-o.hu"));

        set_default(None);
        assert_eq!(resolved(), None);
    }

    #[test]
    fn production_chosen_before_it_moved_is_production_at_its_new_address() {
        assert_eq!(
            moved_to("Steel.Dornyayse.hu:443").zip(moved_to("salg-o.hu").or(Some("stays"))),
            Some(("https://salg-o.hu", "stays"))
        );
        assert_eq!(
            normalise("https://steel.dornyayse.hu/").as_deref(),
            Some("https://salg-o.hu")
        );
        assert_eq!(
            normalise("https://salg-o.hu").as_deref(),
            Some("https://salg-o.hu")
        );
        assert_eq!(
            normalise("https://steel.meshons.hu").as_deref(),
            Some("https://steel.meshons.hu")
        );
    }

    #[test]
    fn blank_and_slash_only_are_not_a_cloud() {
        assert_eq!(normalise("  "), None);
        assert_eq!(normalise("/"), None);
        assert_eq!(
            normalise(" https://a.example/ "),
            Some("https://a.example".to_owned())
        );
        // Several trailing slashes, which a copy-paste out of a browser produces.
        assert_eq!(
            normalise("https://a.example///"),
            Some("https://a.example".to_owned())
        );
    }

    #[test]
    fn choosing_something_blank_clears_rather_than_stores_it() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        choose(Some("   ".to_owned()));
        assert_eq!(chosen(), None);
        choose(None);
    }

    #[test]
    fn the_built_in_choices_are_offered_when_nothing_is_configured() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: serialised against the other tests that read the environment.
        unsafe { std::env::remove_var("STEEL_CLOUD_CHOICES") };
        let offered = choices();
        assert_eq!(offered.len(), 2);
        assert_eq!(offered[0].label, "Production");
        assert!(offered.iter().all(|c| c.url.starts_with("https://")));
        assert!(offered.iter().all(|c| !c.url.ends_with('/')));
    }

    #[test]
    fn a_configured_list_replaces_the_built_in_one_and_skips_nonsense() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: serialised against the other tests that read the environment.
        unsafe {
            std::env::set_var(
                "STEEL_CLOUD_CHOICES",
                "Staging=https://s.example/,rubbish,=x,Live=https://l.example",
            )
        };
        let offered = choices();
        unsafe { std::env::remove_var("STEEL_CLOUD_CHOICES") };

        assert_eq!(offered.len(), 2);
        assert_eq!(
            offered[0],
            CloudChoice {
                label: "Staging".into(),
                url: "https://s.example".into(),
                kind: CloudKind::unstated()
            }
        );
        assert_eq!(offered[1].label, "Live");
    }

    /// Real or test, and what happens when nobody says.
    ///
    /// The default is the whole point of the test. `unstated()` is `Real`, so a deployment
    /// somebody forgot to mark reads as real — a moment of confusion about where a practice
    /// event went. The other way round invites somebody to practise on Saturday's race.
    #[test]
    fn a_deployment_says_whether_it_is_real_or_a_place_to_practise() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());

        // The built-in pair carries it without any configuration.
        unsafe { std::env::remove_var("STEEL_CLOUD_CHOICES") };
        let built_in = choices();
        assert_eq!(built_in[0].kind, CloudKind::Real, "Production is real");
        assert_eq!(built_in[1].kind, CloudKind::Test, "Development is not");

        unsafe {
            std::env::set_var(
                "STEEL_CLOUD_CHOICES",
                "Live=https://live.example,Sandbox=https://sand.example|test,Other=https://o.example|REAL",
            )
        };
        let offered = choices();
        unsafe { std::env::remove_var("STEEL_CLOUD_CHOICES") };
        assert_eq!(offered[0].kind, CloudKind::Real, "unmarked is real");
        assert_eq!(offered[1].kind, CloudKind::Test);
        assert_eq!(
            offered[2].kind,
            CloudKind::Real,
            "the marker is not case-sensitive"
        );
        // The marker is stripped from the URL rather than left on the end of it.
        assert_eq!(offered[1].url, "https://sand.example");

        // A pipe that is not a marker stays part of what was written, so `normalise` — the
        // one thing that decides what a URL is — still gets the whole string.
        unsafe { std::env::set_var("STEEL_CLOUD_CHOICES", "Odd=https://o.example|weird") };
        let odd = choices();
        unsafe { std::env::remove_var("STEEL_CLOUD_CHOICES") };
        assert_eq!(odd[0].url, "https://o.example|weird");
        assert_eq!(odd[0].kind, CloudKind::Real);
    }

    /// An address the list does not mention is reported as unknown rather than guessed.
    #[test]
    fn a_deployment_nobody_offers_has_no_kind() {
        let _guard = SERIALISE.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { std::env::remove_var("STEEL_CLOUD_CHOICES") };
        assert_eq!(kind_of("https://steel.meshons.hu"), Some(CloudKind::Test));
        assert_eq!(
            kind_of("https://steel.meshons.hu/"),
            Some(CloudKind::Test),
            "trailing slash"
        );
        assert_eq!(kind_of("https://someone.example"), None);
    }
}
