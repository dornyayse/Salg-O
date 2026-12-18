//! Five machines and one competition.
//!
//! [`tests_race_day`](crate::tests_race_day) proves the *conversation* between a cloud, a
//! master and one follower: that each says the right thing when asked. This file asks the
//! question a race actually asks — after an afternoon of everybody working at once, **does
//! every machine hold the same race, and did anything get lost on the way?**
//!
//! Those are different questions, and the second one is not implied by the first. Every
//! exchange can be individually correct and the day can still end with a card read that
//! exists on one laptop, a competitor whose club was edited away by a copy that arrived
//! late, or two machines each convinced they are running the event. Faults of that shape
//! are found by *volume and interleaving*, not by a well-chosen pair of requests.
//!
//! # How it is built
//!
//! Six real stores — a cloud and five venue machines — with no shared state but the
//! network, which is the same stub the three-machine test uses ([`VenueLink`]). The agents
//! are the real ones and, crucially, **tick by hand**: nothing here runs on a timer, so the
//! order things happen in is decided by this file rather than by the scheduler. That is
//! what makes a failure reproducible, and it is the whole reason this is in-process rather
//! than six binaries talking over sockets.
//!
//! What it therefore does *not* cover: the wire. Serialisation, TLS, timeouts and reqwest
//! are `tests/three_machines.rs`, which runs real processes and is `#[ignore]`d.
//!
//! # What is asserted
//!
//! Not "the requests succeeded" — the interesting failures leave every request succeeding.
//! [`Convergence`] compares the *whole* of what each machine holds, document by document,
//! against the master, and counts card reads by their fingerprint so that a read stored
//! twice is a failure rather than a duplicate nobody notices. A race day is scripted, run
//! to quiescence, and the state of all six machines is then held to that.
//!
//! This is the first of three planned steps. It scripts one plausible competition. Seeded
//! interleaving and fault injection — partitions, a master that dies mid-race — build on
//! this and are deliberately not here yet, because the invariants have to be trustworthy
//! before they are used to hunt.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::event::Event;
use crate::follower_agent::{FollowerAgent, FollowerIdentity};
use crate::master_agent::tests::RouterCloud;
use crate::master_agent::{AgentIdentity, MasterAgent};
use crate::master_http::tests::{ready_event, req, services_named};
use crate::readout::{SiReadout, SiReadoutStore};
use crate::services::Services;
use crate::tests_race_day::{VenueLink, machine};

/// How many venue machines take part, the first of which runs the race.
const MACHINES: usize = 5;

/// The format every machine in this file is working on.
const FORMAT: &str = "multiday";

/// One venue machine and the agent that keeps it in step.
struct Laptop {
    name: String,
    services: Arc<Services>,
    /// Absent on the machine running the race, which has a [`MasterAgent`] instead.
    follower: Option<FollowerAgent<VenueLink>>,
    /// Whether this machine can reach the one running the race.
    ///
    /// Cutting it is what a partition *is* here: the follower falls back to the cloud for
    /// what it wants to say, and stops copying until the wire is mended. Shared with the
    /// link inside the agent, so it can be cut mid-race without rebuilding anything.
    wire: Arc<std::sync::atomic::AtomicBool>,
    /// Whether this machine can reach the cloud — the *other* half of being disconnected.
    uplink: Arc<std::sync::atomic::AtomicBool>,
}

impl Laptop {
    fn cut_off(&self, yes: bool) {
        self.wire.store(!yes, std::sync::atomic::Ordering::Relaxed);
    }

    fn is_cut_off(&self) -> bool {
        !self.wire.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Everything unplugged: no master, no cloud. A venue with no uplink.
    fn alone(&self, yes: bool) {
        self.cut_off(yes);
        self.uplink.store(!yes, std::sync::atomic::Ordering::Relaxed);
    }
}

/// The cloud, five laptops, and the race they are all working on.
struct Competition {
    cloud: Arc<Services>,
    laptops: Vec<Laptop>,
    master: MasterAgent<RouterCloud>,
    /// Which laptop is running the race. Zero until somebody takes over.
    master_index: usize,
    event: Event,
    _dirs: Vec<tempfile::TempDir>,
}

impl Competition {
    /// Six stores, one event, and the first laptop holding the race.
    async fn open() -> Result<Self> {
        let (cloud, cloud_dir) = services_named("cloud");
        let eid = ready_event(&cloud).await;
        let event = cloud.events.get(&eid).await?.expect("the event the cloud just made");

        let mut dirs = vec![cloud_dir];
        let mut laptops = Vec::new();
        for index in 0..MACHINES {
            let name = format!("laptop-{index}");
            let (services, dir) = machine(&name, &event).await;
            dirs.push(dir);
            let wire = crate::tests_race_day::reachable(true);
            let uplink = crate::tests_race_day::reachable(true);
            let follower = (index > 0).then(|| {
                let identity = FollowerIdentity {
                    client_id: name.clone(),
                    client_name: name.clone(),
                };
                FollowerAgent::new(
                    VenueLink {
                        master: Arc::clone(&laptops_first(&laptops)),
                        cloud: cloud.clone(),
                        // Everybody is in the same building. Machines that are *not* are
                        // the next step's business.
                        lan: Arc::clone(&wire),
                        internet: Arc::clone(&uplink),
                        uid: "alice".to_owned(),
                        identity: identity.clone(),
                    },
                    identity,
                )
            });
            laptops.push(Laptop { name, services, follower, wire, uplink });
        }

        let mut master = MasterAgent::new(
            RouterCloud { cloud: cloud.clone(), uid: "alice".to_owned() },
            AgentIdentity {
                instance_id: "laptop-0".to_owned(),
                instance_name: "the finish".to_owned(),
                lan_url: Some("http://192.168.1.10:1421".to_owned()),
            },
        );
        master.claim(&laptops[0].services, &event).await?;
        // A fresh claim is shut to the internet (`master::accepts_by_default`). This is a
        // day where people write from home as well as from the venue, so the race is opened
        // — deliberately, as somebody would have to.
        cloud
            .master
            .set_accepts_cloud_changes(&event.slug, true, &crate::Actor::system())
            .await?;

        Ok(Self { cloud, laptops, master, master_index: 0, event, _dirs: dirs })
    }

    fn running_the_race(&self) -> &Arc<Services> {
        &self.laptops[self.master_index].services
    }

    /// Everything settles: ticked until nothing moves, not a fixed number of passes.
    ///
    /// A fixed count is the classic way to write a test that passes for the wrong reason —
    /// three passes are enough today, a fourth becomes necessary when a step is added, and
    /// the assertion that fails is a distant one about missing data. This stops when a
    /// whole round changes nothing, and fails loudly if that never happens: a system that
    /// will not settle is exactly the fault worth hearing about.
    async fn settle(&mut self) -> Result<usize> {
        for round in 1..=40 {
            let running = self.laptops[self.master_index].services.clone();
            let report = self.master.tick(&running, &self.event).await?;
            let mut moved = report.collected > 0 || report.applied > 0 || report.pushed > 0;

            for laptop in self.laptops.iter_mut() {
                let Some(follower) = laptop.follower.as_mut() else { continue };
                let copied = follower.tick(&laptop.services, &self.event).await.unwrap_or_default();
                moved |= copied.copied > 0 || copied.snapshotted || copied.relayed > 0 || copied.resolved > 0;
            }
            if !moved {
                return Ok(round);
            }
        }
        anyhow::bail!("the machines never settled — something is being re-sent for ever")
    }

    /// What every machine holds, for comparison.
    async fn look(&self) -> Result<Vec<(String, Holdings)>> {
        let mut seen = Vec::new();
        for laptop in &self.laptops {
            seen.push((laptop.name.clone(), Holdings::of(&laptop.services, &self.event).await?));
        }
        seen.push(("cloud".to_owned(), Holdings::of(&self.cloud, &self.event).await?));
        Ok(seen)
    }
}

/// The first laptop's services, for the followers that point at it.
///
/// Written as a function because the list is still being built when a follower needs it —
/// the alternative is two passes over the machines, which reads worse than this does.
fn laptops_first(built: &[Laptop]) -> Arc<Services> {
    built.first().expect("the master is made first").services.clone()
}

/// Everything one machine holds about the race, in a shape two machines can be compared in.
#[derive(Debug, Default, PartialEq, Eq)]
struct Holdings {
    /// Competitors by id, each as the whole document.
    competitors: BTreeMap<String, Value>,
    /// Card reads by id.
    readouts: BTreeMap<String, Value>,
}

impl Holdings {
    async fn of(services: &Arc<Services>, event: &Event) -> Result<Self> {
        let core = services.events.core();
        let competitors = core
            .get_by_prefix::<Value>(
                &crate::format_host::data_namespace(&event.slug, FORMAT, "competitors"),
                "",
                "$",
            )
            .await?
            .into_iter()
            .collect();
        let readouts = core
            .get_by_prefix::<Value>(&SiReadoutStore::namespace(&event.slug), "", "$")
            .await?
            .into_iter()
            // The fingerprint index lives under the same prefix and is not a card read.
            .filter(|(key, _)| !key.starts_with('_'))
            .collect();
        Ok(Self { competitors, readouts })
    }

    /// The card reads by what was actually on the card, rather than by record id.
    ///
    /// Two records with one fingerprint are one read stored twice — a re-read after a lost
    /// response, or a replication that applied something already applied. It is invisible
    /// in a count of rows and it is the reason this is here.
    fn reads_by_fingerprint(&self) -> Result<BTreeMap<String, usize>> {
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        for doc in self.readouts.values() {
            let readout: SiReadout = serde_json::from_value(doc.clone())?;
            *seen.entry(readout.fingerprint()).or_default() += 1;
        }
        Ok(seen)
    }
}

/// A card read as the finish would record it.
fn card(number: &str, controls: &[(u32, u32)]) -> Value {
    let punches: Vec<Value> = controls
        .iter()
        .map(|(control, timestamp)| json!({ "control": control.to_string(), "timestamp": timestamp }))
        .collect();
    json!({ "id": format!("read-{number}"), "card_number": number, "punches": punches })
}

/// An entry, as a change one machine hands to the one running the race.
fn entry(id: &str, name: &str) -> Value {
    json!({
        "id": id,
        "kind": "plugin_create",
        "plugin_id": FORMAT,
        "collection": "competitors",
        "doc": { "name": name, "category_id": "cat-1", "si_card": id.trim_start_matches("i-") },
    })
}

/// Hands a change to a machine, as a person at that machine would.
///
/// **Two answers are both right**, which is the point of the helper. A machine that is
/// running the race applies the change on the spot and says so (200); a machine that is not
/// writes it down for the one that is (202). A test that demanded 200 would be asserting
/// that everybody types into the finish laptop, which is the opposite of what this file is
/// about — so the check is that it was taken, and the rest of the test is about where it
/// ends up.
async fn submit(services: &Arc<Services>, event: &Event, body: Value) -> Value {
    let (status, said) =
        req(services, "POST", &format!("/api/events/{}/queue", event.id), Some("alice"), Some(body))
            .await;
    assert!(
        status == StatusCode::OK || status == StatusCode::ACCEPTED,
        "the change was refused ({status}): {said}"
    );
    said
}

/// Reads a card into the machine running the race.
///
/// Card reads go to the master and nowhere else — the route refuses them anywhere a race is
/// being run elsewhere — so a helper "reading a card" is a helper's laptop posting to the
/// finish, which is exactly what the application does.
async fn read_card(master: &Arc<Services>, event: &Event, card: Value) -> (StatusCode, Value) {
    req(
        master,
        "POST",
        &format!("/api/events/{}/readouts", event.id),
        Some("alice"),
        Some(json!({ "readouts": [card] })),
    )
    .await
}

/// One competition, run by five machines, and the state they are all left in.
///
/// The script is deliberately mundane: entries typed in several places at once, cards read
/// through the afternoon, machines copying while it happens. Nothing here is adversarial —
/// that is the next step — and it still exercises the thing worth exercising, which is that
/// a day's worth of ordinary traffic converges.
#[tokio::test]
async fn five_machines_and_one_afternoon_end_up_holding_the_same_race() {
    let mut race = Competition::open().await.unwrap();

    // Registration, in four places at once. Two of them are on machines that are not
    // running the race, so their entries travel: laptop → master → everybody.
    let mut expected_names: Vec<String> = Vec::new();
    for (index, name) in
        ["Anna", "Bea", "Csilla", "Dóra", "Emese", "Franciska", "Gizella", "Hanna"]
            .into_iter()
            .enumerate()
    {
        let at = &race.laptops[index % MACHINES].services.clone();
        submit(at, &race.event, entry(&format!("i-{index}"), name)).await;
        expected_names.push(name.to_owned());
    }

    // Somebody at home adds one through the cloud, which the master collects.
    submit(&race.cloud, &race.event, entry("i-8", "Ilona")).await;
    expected_names.push("Ilona".to_owned());
    expected_names.sort();

    race.settle().await.unwrap();

    // The race itself: nine cards read at the finish, interleaved with the copying.
    let master = race.running_the_race().clone();
    for (index, number) in ["0", "1", "2", "3", "4", "5", "6", "7", "8"].into_iter().enumerate() {
        let (status, said) = read_card(
            &master,
            &race.event,
            card(number, &[(31, 600 + index as u32), (32, 700 + index as u32)]),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "reading card {number} said {said}");
        // Copying happens *during* the race, not after it: a follower that only ever
        // catches up at the end is not the thing being tested.
        if index % 3 == 2 {
            race.settle().await.unwrap();
        }
    }
    race.settle().await.unwrap();

    // ---- what must be true of the whole day ----

    let holdings = race.look().await.unwrap();
    let (_, truth) = &holdings[0];

    assert_eq!(
        truth.competitors.len(),
        expected_names.len(),
        "the machine running the race holds every entry"
    );
    assert_eq!(truth.readouts.len(), 9, "and every card read");

    let mut names: Vec<String> = truth
        .competitors
        .values()
        .map(|c| c["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    names.sort();
    assert_eq!(names, expected_names);

    for (name, held) in &holdings {
        // The whole document, not a count: a copy that arrived with a field missing is the
        // failure that a length check waves through.
        assert_eq!(
            held.competitors, truth.competitors,
            "{name} holds different entries from the machine running the race"
        );
        assert_eq!(
            held.readouts, truth.readouts,
            "{name} holds different card reads from the machine running the race"
        );

        // Nothing read twice. Counted by what was on the card, so a second record of one
        // read is caught even though it has an id of its own.
        let by_card = held.reads_by_fingerprint().unwrap();
        assert_eq!(by_card.len(), 9, "{name} should hold nine distinct reads");
        let repeated: Vec<_> = by_card.iter().filter(|(_, count)| **count > 1).collect();
        assert!(repeated.is_empty(), "{name} stored the same read more than once: {repeated:?}");
    }
}

/// A card held to the station twice is one run, everywhere.
///
/// The realistic duplicate is not an entry applied twice — that is idempotent, since the
/// record has an id and the second write lands on the first. It is the operator holding the
/// card again because the screen did not react, which produces a **new record id for a read
/// that already happened**. Nothing about that is visible in a count of rows; it shows up as
/// a competitor with two finishes, hours later, in the results.
///
/// So the fingerprint — the card's number and its punches — is what "the same read" means
/// here, and this is the test that makes the invariant in the convergence test mean
/// something rather than being a line that can never fail.
#[tokio::test]
async fn the_same_card_read_twice_is_one_run_on_every_machine() {
    let mut race = Competition::open().await.unwrap();
    submit(race.running_the_race(), &race.event, entry("i-0", "Anna")).await;
    race.settle().await.unwrap();

    let master = race.running_the_race().clone();
    let punches = [(31u32, 601u32), (32, 702)];

    let mut first = card("0", &punches);
    first["id"] = json!("read-first");
    let (status, said) = read_card(&master, &race.event, first).await;
    assert_eq!(status, StatusCode::OK, "the first read said {said}");

    // The same card, held again after a screen that did not react: identical contents, a
    // fresh id, exactly as the application would generate one.
    let mut again = card("0", &punches);
    again["id"] = json!("read-again");
    let (status, said) = read_card(&master, &race.event, again).await;
    assert_eq!(status, StatusCode::OK, "the second read said {said}");

    // A genuinely different run on the same card — cleared and used by somebody else — is
    // a second read and must survive, or the protection above would be eating real data.
    let mut second_runner = card("0", &[(31, 900), (32, 1000)]);
    second_runner["id"] = json!("read-other");
    read_card(&master, &race.event, second_runner).await;

    race.settle().await.unwrap();

    for (name, held) in race.look().await.unwrap() {
        let by_card = held.reads_by_fingerprint().unwrap();
        assert_eq!(
            by_card.len(),
            2,
            "{name} should hold two runs — the one read twice, and the other runner"
        );
        for (print, count) in by_card {
            assert_eq!(count, 1, "{name} stored {print} more than once");
        }
    }
}

/// Settling twice must not change anything the second time.
///
/// The property is idempotence, and it is worth its own test because the failure is quiet:
/// an agent that re-applies what it has already applied still converges, still passes every
/// assertion above, and grows the log for ever — a race that gets slower through the
/// afternoon and is fine again tomorrow, which is the hardest kind of report to act on.
#[tokio::test]
async fn a_quiet_afternoon_adds_nothing() {
    let mut race = Competition::open().await.unwrap();

    for (index, name) in ["Anna", "Bea", "Csilla"].into_iter().enumerate() {
        let at = race.laptops[index % MACHINES].services.clone();
        submit(&at, &race.event, entry(&format!("i-{index}"), name)).await;
    }
    let master = race.running_the_race().clone();
    read_card(&master, &race.event, card("0", &[(31, 601)])).await;
    race.settle().await.unwrap();

    let before = race.look().await.unwrap();

    // Nothing happens, several times over.
    let rounds = race.settle().await.unwrap();
    assert_eq!(rounds, 1, "a settled race should take one pass to notice it is settled");

    let after = race.look().await.unwrap();
    for ((name, was), (_, now)) in before.iter().zip(after.iter()) {
        assert_eq!(was, now, "{name} changed while nothing was happening");
    }
}

/// Every machine agrees on who is in the race, and nobody is holding a stale copy.
///
/// Deliberately separate from the convergence test: this one edits a document that already
/// exists on every machine, which is the case where a late copy can overwrite a newer one.
#[tokio::test]
async fn an_edit_reaches_every_machine_and_does_not_come_back() {
    let mut race = Competition::open().await.unwrap();

    submit(race.running_the_race(), &race.event, entry("i-0", "Anna")).await;
    race.settle().await.unwrap();

    let holdings = race.look().await.unwrap();
    let (id, _) = holdings[0].1.competitors.iter().next().expect("Anna is somewhere");
    let id = id.clone();

    // Edited on a machine that is not running the race, so the change travels to the master
    // and back out to everybody including the one it came from.
    submit(
        &race.laptops[3].services.clone(),
        &race.event,
        json!({
            "id": "i-edit",
            "kind": "plugin_update",
            "plugin_id": FORMAT,
            "collection": "competitors",
            "doc_id": id,
            "doc": { "name": "Anna Kovács", "category_id": "cat-1", "si_card": "0" },
        }),
    )
    .await;

    race.settle().await.unwrap();

    let holdings = race.look().await.unwrap();
    let names: HashSet<String> = holdings
        .iter()
        .map(|(_, held)| {
            held.competitors
                .values()
                .map(|c| c["name"].as_str().unwrap_or_default().to_owned())
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect();
    assert_eq!(
        names.len(),
        1,
        "every machine should show one name for Anna, and they disagree: {names:?}"
    );
    assert!(names.into_iter().next().unwrap().contains("Kovács"), "the edit should have landed");
}

// ---------------------------------------------------------------------------------------
// Seeded interleaving, and the faults a race day actually produces.
// ---------------------------------------------------------------------------------------

/// A tiny, deterministic source of randomness.
///
/// Written here rather than pulled in, because the requirement is not good randomness — it
/// is *the same* randomness on every machine and every day. A generator from a crate is
/// free to improve its algorithm in a patch release, and the seed printed by a failing run
/// last month would then replay a different afternoon. SplitMix64 is eight lines and is
/// never going to change.
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number below `bound`, which is all this needs.
    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }

}

/// What can happen next in a race.
///
/// Deliberately the things a *day* does, not the things an API can be made to do: somebody
/// types an entry, a card is read, a machine catches up, a wire is pulled out. The point is
/// to shuffle the order of ordinary events, because that is where these faults live — not
/// to fuzz the routes, which the per-route tests already do.
#[derive(Debug)]
enum Happening {
    /// Somebody types an entry at machine `at`.
    Enter { at: usize, name: String, id: String },
    /// A card is read at the finish.
    Read { number: String },
    /// One machine catches up. Only one, so the others are left behind on purpose.
    CatchUp { which: usize },
    /// The machine running the race does its pass.
    MasterTick,
    /// A wire is pulled out, or pushed back in.
    Partition { which: usize, cut: bool },
}

impl Competition {
    /// One happening, carried out.
    ///
    /// Failures that are *expected* while partitioned — a follower that cannot reach the
    /// master and falls back to a cloud that is also unreachable — are swallowed here on
    /// purpose. What is under test is the state everything settles into, not whether every
    /// individual attempt succeeded while the network was in pieces.
    async fn carry_out(&mut self, what: &Happening) -> Result<()> {
        match what {
            Happening::Enter { at, name, id } => {
                let services = self.laptops[*at].services.clone();
                // A machine that is cut off cannot reach the master, and its own server
                // still takes the change: that is the outbox, and the change should arrive
                // once the wire is back.
                let _ = req(
                    &services,
                    "POST",
                    &format!("/api/events/{}/queue", self.event.id),
                    Some("alice"),
                    Some(entry(id, name)),
                )
                .await;
            }
            Happening::Read { number } => {
                let master = self.running_the_race().clone();
                let punch = number.parse::<u32>().unwrap_or(0);
                let _ =
                    read_card(&master, &self.event, card(number, &[(31, 600 + punch)])).await;
            }
            Happening::CatchUp { which } => {
                let laptop = &mut self.laptops[*which];
                if let Some(follower) = laptop.follower.as_mut() {
                    // A partitioned machine's tick fails, and that is the correct outcome
                    // rather than a test failure: it is a laptop with the wifi off.
                    let _ = follower.tick(&laptop.services, &self.event).await;
                }
            }
            Happening::MasterTick => {
                let running = self.laptops[self.master_index].services.clone();
                let _ = self.master.tick(&running, &self.event).await;
            }
            Happening::Partition { which, cut } => {
                self.laptops[*which].cut_off(*cut);
            }
        }
        Ok(())
    }

    /// Mends every wire, so a run can be settled and compared.
    fn mend_everything(&self) {
        for laptop in &self.laptops {
            laptop.alone(false);
        }
    }
}

/// An afternoon, in a shuffled order decided by `seed`.
///
/// Returns what was submitted, so the assertions can be about *what should be there* rather
/// than about what happened to arrive — a test that checks the machines agree, without
/// checking they agree on the right thing, passes just as well when everything was lost.
async fn an_afternoon(race: &mut Competition, seed: u64, steps: usize) -> Result<Vec<String>> {
    let mut dice = Dice(seed);
    let mut expected = Vec::new();
    let mut entered = 0usize;
    let mut read = 0usize;

    for _ in 0..steps {
        let what = match dice.below(10) {
            0 | 1 => {
                let name = format!("Runner {entered}");
                let happening = Happening::Enter {
                    at: dice.below(MACHINES),
                    name: name.clone(),
                    id: format!("i-{entered}"),
                };
                expected.push(name);
                entered += 1;
                happening
            }
            2 | 3 => {
                let happening = Happening::Read { number: format!("{read}") };
                read += 1;
                happening
            }
            4 | 5 | 6 => Happening::CatchUp { which: 1 + dice.below(MACHINES - 1) },
            7 | 8 => Happening::MasterTick,
            _ => {
                // A wire comes out about as often as it goes back in, so a run does not
                // drift into everything being permanently disconnected.
                let which = 1 + dice.below(MACHINES - 1);
                let cut = !race.laptops[which].is_cut_off();
                Happening::Partition { which, cut }
            }
        };
        race.carry_out(&what).await?;
    }

    expected.sort();
    Ok(expected)
}

/// Whatever order the afternoon happened in, everybody ends up holding the same race.
///
/// The seeds are fixed rather than drawn from the clock. A suite that picks a new seed per
/// run finds more in the long term and is untrustworthy in the short: it fails on somebody
/// else's branch, for a reason nobody can reproduce, and gets marked flaky and ignored.
/// These twelve are replayed identically on every machine for ever, and looking for a new
/// one is a deliberate act — `an_afternoon` takes any seed and any length, so a hunt is a
/// one-line change run locally.
///
/// **It is a minute of CI, and the length is not padding.** Trimmed to eight seeds of
/// forty-five steps it still caught the duplicate-entry fault it was written from, and
/// stopped catching the *half*-fixed version of it — the interleaving that exposed that one
/// needed sixty steps to happen at all. A suite tuned down until it finds nothing is worse
/// than a slow one, because it keeps the appearance of cover.
#[tokio::test]
async fn any_order_of_an_afternoon_converges() {
    for seed in 1..=12u64 {
        let mut race = Competition::open().await.unwrap();
        let expected = an_afternoon(&mut race, seed, 60).await.unwrap();

        // The wires are mended and everything is allowed to finish. A race is judged after
        // the equipment is back, not during.
        race.mend_everything();
        race.settle()
            .await
            .unwrap_or_else(|e| panic!("seed {seed} never settled: {e}"));

        let holdings = race.look().await.unwrap();
        let (_, truth) = &holdings[0];

        let mut names: Vec<String> = truth
            .competitors
            .values()
            .map(|c| c["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        names.sort();
        assert_eq!(
            names, expected,
            "seed {seed}: the machine running the race is missing entries that were typed in"
        );

        for (name, held) in &holdings {
            assert_eq!(
                held.competitors, truth.competitors,
                "seed {seed}: {name} disagrees about the entries"
            );
            assert_eq!(
                held.readouts, truth.readouts,
                "seed {seed}: {name} disagrees about the card reads"
            );
            let by_card = held.reads_by_fingerprint().unwrap();
            let twice: Vec<_> = by_card.iter().filter(|(_, count)| **count > 1).collect();
            assert!(twice.is_empty(), "seed {seed}: {name} stored a read twice: {twice:?}");
        }
    }
}

/// A laptop that loses the network keeps working, and catches up when it comes back.
///
/// The one every helper has lived through: the wifi drops in the middle of registration,
/// they keep typing because the software in front of them keeps accepting, and the question
/// is whether the twenty entries typed into a disconnected laptop exist afterwards.
#[tokio::test]
async fn what_was_typed_while_the_wifi_was_out_arrives_afterwards() {
    let mut race = Competition::open().await.unwrap();

    submit(race.running_the_race(), &race.event, entry("i-0", "Anna")).await;
    race.settle().await.unwrap();

    // The wire comes out of laptop 2.
    race.laptops[2].alone(true);

    for index in 1..=5 {
        let at = race.laptops[2].services.clone();
        submit(&at, &race.event, entry(&format!("i-{index}"), &format!("Away {index}"))).await;
        // It tries, and cannot reach anybody. This must not lose anything.
        race.carry_out(&Happening::CatchUp { which: 2 }).await.unwrap();
        race.carry_out(&Happening::MasterTick).await.unwrap();
    }

    // Nothing of theirs has reached the race yet — otherwise the test below would prove
    // nothing about the outbox.
    let holdings = race.look().await.unwrap();
    assert_eq!(
        holdings[0].1.competitors.len(),
        1,
        "a disconnected laptop should not be able to write to the race"
    );

    race.laptops[2].alone(false);
    race.settle().await.unwrap();

    let holdings = race.look().await.unwrap();
    let (_, truth) = &holdings[0];
    let mut names: Vec<String> = truth
        .competitors
        .values()
        .map(|c| c["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    names.sort();
    assert_eq!(
        names,
        vec!["Anna", "Away 1", "Away 2", "Away 3", "Away 4", "Away 5"],
        "everything typed while the wifi was out should arrive once it is back"
    );
    for (name, held) in &holdings {
        assert_eq!(held.competitors, truth.competitors, "{name} disagrees after the wire is back");
    }
}
/// One entry, typed once, is one competitor — however many roads it took to arrive.
///
/// Found by the seeded afternoon above, and kept as its own test because the fault is
/// specific and the fix is easy to undo by accident.
///
/// A laptop off the venue network can still reach the cloud, so a change typed on it goes
/// that way and the machine running the race collects it. The laptop is not told — the
/// outcome was written into the *cloud's* queue, not its own — so when its network comes
/// back it offers the same change again, directly this time. The id is the same, and the id
/// is the whole of what makes retrying a change safe; but the master had never seen that id
/// in its own queue, because collecting from the cloud did not put it there.
///
/// The result was two competitors with one card, on every machine, discovered in the
/// results. Both halves are fixed: a collected change is written down here as settled, and
/// a collected change whose id is already settled here is not applied again.
#[tokio::test]
async fn a_change_offered_twice_by_two_roads_is_one_change() {
    let mut race = Competition::open().await.unwrap();
    // The laptop has caught up once, as it would have on the morning of the race.
    race.settle().await.unwrap();

    // A laptop away from the venue network: it can still reach the cloud.
    race.laptops[1].cut_off(true);

    // One entry, typed once, on that laptop.
    submit(&race.laptops[1].services.clone(), &race.event, entry("i-77", "Anna")).await;

    // It relays what it is holding — to the cloud, since the master is unreachable.
    race.carry_out(&Happening::CatchUp { which: 1 }).await.unwrap();
    // The master collects it from the cloud and applies it.
    race.carry_out(&Happening::MasterTick).await.unwrap();

    assert_eq!(
        race.look().await.unwrap()[0].1.competitors.len(),
        1,
        "the change should have reached the race through the cloud"
    );

    // The wire comes back, and the laptop relays again.
    race.laptops[1].cut_off(false);
    race.settle().await.unwrap();

    let holdings = race.look().await.unwrap();
    assert_eq!(
        holdings[0].1.competitors.len(),
        1,
        "one entry, typed once, became {} competitors",
        holdings[0].1.competitors.len()
    );
}

impl Competition {
    /// The machine running the race goes away without saying so.
    ///
    /// A dead master is not a released one. Nothing is handed over and nothing is
    /// announced — the laptop is closed, or its battery is flat, or somebody trod on the
    /// cable — and what tells everybody else is the lease going quiet. So this is modelled
    /// exactly that way: the lease is left in place and backdated past its own life. The
    /// alternative, calling `release`, would be testing the polite case and calling it the
    /// rude one.
    async fn the_master_dies(&self) -> Result<()> {
        for store in [&self.cloud, &self.laptops[0].services] {
            let namespace = crate::master::master_namespace(&self.event.slug);
            let Some(mut lease) =
                store.events.core().get::<Value>(&namespace, "lease").await?
            else {
                continue;
            };
            let long_ago = chrono::Utc::now() - chrono::Duration::seconds(60 * 60);
            lease["heartbeat_at"] = json!(long_ago.to_rfc3339());
            store
                .events
                .core()
                .set(&namespace, "lease", &lease, crate::audit::Actor::system().context("a flat battery"))
                .await?;
        }
        Ok(())
    }

    /// Another machine picks the race up, and becomes the one everybody follows.
    async fn takes_over(&mut self, which: usize) -> Result<()> {
        let mut taking = MasterAgent::new(
            RouterCloud { cloud: self.cloud.clone(), uid: "alice".to_owned() },
            AgentIdentity {
                instance_id: self.laptops[which].name.clone(),
                instance_name: self.laptops[which].name.clone(),
                lan_url: Some(format!("http://192.168.1.{}:1421", 10 + which)),
            },
        );
        // Asked for: a borrow outlives a day of silence, so the race moves only when somebody
        // takes it off the machine that went quiet.
        taking.take_over(&self.laptops[which].services, &self.event).await?;

        // Everybody else now follows the new one, including the machine that used to run
        // the race — which is what a laptop coming back from the dead has to do.
        let new_master = self.laptops[which].services.clone();
        for (index, laptop) in self.laptops.iter_mut().enumerate() {
            if index == which {
                laptop.follower = None;
                continue;
            }
            let identity = FollowerIdentity {
                client_id: laptop.name.clone(),
                client_name: laptop.name.clone(),
            };
            laptop.follower = Some(FollowerAgent::new(
                VenueLink {
                    master: new_master.clone(),
                    cloud: self.cloud.clone(),
                    lan: Arc::clone(&laptop.wire),
                    internet: Arc::clone(&laptop.uplink),
                    uid: "alice".to_owned(),
                    identity: identity.clone(),
                },
                identity,
            ));
        }
        self.master = taking;
        self.master_index = which;
        Ok(())
    }
}

/// The laptop running the race dies, another picks it up, and the race carries on.
///
/// The worst afternoon this software has to survive, and the one nobody rehearses: the
/// finish laptop is gone with the race on it, and the only copies are on machines that were
/// following it. What must be true afterwards is not that nothing was lost — a change that
/// only ever existed on the dead machine and reached nobody is gone, and no amount of
/// protocol brings it back — but that everything which *had* reached anybody is still here,
/// and that the race has exactly one master again.
#[tokio::test]
async fn the_race_survives_the_laptop_running_it() {
    let mut race = Competition::open().await.unwrap();

    for (index, name) in ["Anna", "Bea", "Csilla", "Dóra"].into_iter().enumerate() {
        let at = race.laptops[index % MACHINES].services.clone();
        submit(&at, &race.event, entry(&format!("i-{index}"), name)).await;
    }
    let master = race.running_the_race().clone();
    read_card(&master, &race.event, card("0", &[(31, 601)])).await;
    read_card(&master, &race.event, card("1", &[(31, 602)])).await;

    race.settle().await.unwrap();

    // The machine that will end up running the race is taken off the network *first*, and
    // then misses things. Otherwise this test proves very little: a follower that was up to
    // date a second ago obviously still holds everything, and the hard case — the one that
    // decides whether a race can be rescued — is the laptop that was behind when the finish
    // laptop died and has to recover what it never saw.
    race.laptops[2].cut_off(true);
    for (index, name) in ["Emese", "Franciska"].into_iter().enumerate() {
        let at = race.laptops[1].services.clone();
        submit(&at, &race.event, entry(&format!("i-{}", 4 + index), name)).await;
    }
    read_card(&master, &race.event, card("2", &[(31, 603)])).await;
    race.settle().await.unwrap();

    // What the race holds, and what the machine about to take it over is missing.
    let before = race.look().await.unwrap();
    let known_entries = before[0].1.competitors.clone();
    let known_reads = before[0].1.readouts.clone();
    assert_eq!(known_entries.len(), 6, "the race has six entries before the laptop dies");
    assert!(
        before[2].1.competitors.len() < known_entries.len(),
        "the machine that takes over has to be genuinely behind, or this proves nothing"
    );

    // And then the laptop is gone.
    race.the_master_dies().await.unwrap();

    // Its network comes back, and it is the machine that takes the race on.
    race.laptops[2].cut_off(false);
    race.takes_over(2).await.unwrap();
    race.settle().await.unwrap();

    // One master, and it is the new one.
    let lease = race
        .cloud
        .master
        .live(&race.event.slug)
        .await
        .unwrap()
        .expect("somebody is running the race");
    assert_eq!(lease.instance_id, "laptop-2", "the machine that took over should hold the race");

    // The race is still the race: everything everybody had seen is still on the machine
    // now running it, and on every other machine.
    let after = race.look().await.unwrap();
    let now_master = &after[2].1;
    for (id, doc) in &known_entries {
        assert_eq!(now_master.competitors.get(id), Some(doc), "an entry was lost in the handover");
    }
    for (id, doc) in &known_reads {
        assert_eq!(now_master.readouts.get(id), Some(doc), "a card read was lost in the handover");
    }

    // And the race keeps working: an entry typed after the takeover reaches everybody.
    submit(&race.laptops[4].services.clone(), &race.event, entry("i-9", "Gizella")).await;
    race.settle().await.unwrap();

    let after = race.look().await.unwrap();
    let truth = &after[2].1;
    assert_eq!(truth.competitors.len(), 7, "the entry made after the takeover should be there");
    for (name, held) in &after {
        assert_eq!(
            held.competitors, truth.competitors,
            "{name} disagrees with the machine now running the race"
        );
    }
}
