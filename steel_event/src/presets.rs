//! Presets: named sets of an event's settings, kept for the whole deployment.
//!
//! An organiser picks one when creating an event and it fills in the settings — the answers of
//! the schema's config that are settings at all, never what is asked only at creation, never a
//! generated seed, and never anything that lives in documents (how many rounds there are).
//! Administrators edit them. A deployment starts with two, written once, the first time the
//! list is read. `docs/EVENT_VERSIONS.md`.

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use steel_core::Core;

use crate::audit::Actor;

const NAMESPACE: &str = "presets";
/// Written once the starting presets have been: deleting one of them must not bring it back.
const SEEDED: &str = "_seeded";

/// One preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// Stable, and what an event records it was made from.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// The format and schema its settings answer.
    pub plugin_id: String,
    pub schema_id: String,
    /// The settings, as the schema's config stores them.
    #[serde(default)]
    pub config: Map<String, Value>,
    #[serde(default)]
    pub updated_at: String,
    /// The slip a competition made from it starts with; `None`, the format's template.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print_template: Option<crate::event::SlipTemplate>,
    /// The rounds a competition made from it starts with; `None` where it says nothing of them,
    /// and the format's own start is used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stages: Option<Vec<PresetStage>>,
    /// The organisation whose template it is: made by its staff from one of its competitions, and
    /// offered to its members alone. `None`, the deployment's, for everybody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
    /// The federation's championship it is, by its short name in the Bajnoki rendszer (A.2): one
    /// made from it starts with its categories (`Format::championship_documents`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub championship: Option<String>,
    /// The championships it is one race of (`eoc`, `woc`…): what is asked first, where a level of race
    /// has several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<String>,
    /// The categories usually run beside it, which are made with it unless somebody says not.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub side_categories: Vec<String>,
    /// Those categories by name, for who is choosing.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
}

/// The preset that is only a name: no settings of its own, so its base is the format's
/// defaults. Every event has a preset, and this is the one it has when nobody chose another.
/// Never stored, never edited.
pub const EMPTY: &str = "empty";

fn empty() -> Preset {
    Preset {
        id: EMPTY.into(),
        name: "Üres".into(),
        description: String::new(),
        plugin_id: String::new(),
        schema_id: String::new(),
        config: Map::new(),
        updated_at: String::new(),
        print_template: None,
        stages: None,
        org: None,
        championship: None,
        series: None,
        side_categories: Vec::new(),
        categories: Vec::new(),
    }
}

/// Whether `preset` can be the base of an event on this format and schema: its own, or the
/// empty one, which fits all.
pub fn fits(preset: &Preset, plugin_id: &str, schema_id: &str) -> bool {
    preset.id == EMPTY || (preset.plugin_id == plugin_id && preset.schema_id == schema_id)
}

/// One round a competition made from a preset starts with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PresetStage {
    pub name: String,
    /// Days after the first one: 0 is the first day, and several rounds may share a day.
    #[serde(default)]
    pub day: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub zero_time: String,
    /// What it answers for itself (`ConfigField::per_stage`, `Format::round_settings`).
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    pub settings: Map<String, Value>,
}

fn stage(name: &str, day: i64, zero_time: &str, settings: Value) -> PresetStage {
    PresetStage {
        name: name.into(),
        day,
        zero_time: zero_time.into(),
        settings: settings.as_object().cloned().unwrap_or_default(),
    }
}

/// What the starting presets were called before their ids said what kind of race they are, and one
/// that became part of another: the old id, the new. A deployment's are renamed on the first read ([`list`]); an event keeps the id it
/// was made with, and [`canonical`] says which preset that is.
const RENAMED: [(&str, &str); 12] = [
    ("official_hungarian", "individual_one_round"),
    // Two stages in a day were a template beside the one of several days: one race of several stages.
    ("two_rounds", "individual_multi_day"),
    ("individual_two_rounds_one_day", "individual_multi_day"),
    ("series", "individual_multi_day"),
    ("qualification_final", "individual_qualification_final"),
    ("knockout", "individual_knockout_sprint"),
    ("mikrosprint", "individual_mikrosprint"),
    ("matrix", "individual_promotional"),
    ("team_sum", "team_summed_times"),
    ("team_championship", "team_championship_ocsb"),
    ("collecting", "team_collecting_controls"),
    ("relay", "relay_combinations"),
];

/// The id a preset has now, for one an event or an older build may know by another.
pub fn canonical(id: &str) -> &str {
    RENAMED.iter().find(|(old, _)| *old == id).map_or(id, |(_, new)| new)
}

/// The presets a deployment comes with, in the order the create screen shows them. An id begins
/// with whose result the race is: `individual`, `team` or `relay`.
fn starting() -> Vec<Preset> {
    let individual = |id: &str, name: &str, description: &str, config: Value, stages: Vec<PresetStage>| Preset {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        plugin_id: "multiday".into(),
        schema_id: "individual".into(),
        config: config.as_object().cloned().unwrap_or_default(),
        updated_at: String::new(),
        print_template: None,
        stages: Some(stages),
        org: None,
        championship: None,
        series: None,
        side_categories: Vec::new(),
        categories: Vec::new(),
    };
    let register = || json!({ "registers": ["MTFSZ"] });
    let championship = |which: &str, id: &str, name: &str, description: &str, settings: Value, stages: Vec<PresetStage>| {
        let mut config = json!({ "registers": ["MTFSZ"], "level": "championship", "rules": "mtfsz_championship_2026" });
        if let (Some(config), Some(settings)) = (config.as_object_mut(), settings.as_object()) {
            config.extend(settings.clone());
        }
        let (categories, side_categories) = (classes_of(which, false), classes_of(which, true));
        Preset {
            championship: Some(which.into()),
            side_categories: side_categories[categories.len()..].to_vec(),
            categories,
            ..individual(id, name, description, config, stages)
        }
    };
    // An IOF championship's race: its id says whose result it is, like the others'.
    let iof = |series: &str, race: &str, name: &str, description: &str, settings: Value, stages: Vec<PresetStage>| {
        let (level, rules) = match series {
            "eoc" | "eyoc" => ("continental", "iof_2027"),
            "wmoc" => ("masters", "iof_masters_2027"),
            _ => ("world", "iof_2027"),
        };
        let mut config = json!({ "registers": [], "level": level, "rules": rules });
        if let (Some(config), Some(settings)) = (config.as_object_mut(), settings.as_object()) {
            config.extend(settings.clone());
        }
        let which = format!("{series}_{race}");
        let whose = if race.ends_with("relay") { "relay" } else { "individual" };
        Preset {
            categories: classes_of(&which, false),
            series: Some(series.into()),
            ..individual(&format!("{whose}_championship_{which}"), name, description, config, stages)
        }
        .into_championship(which)
    };
    let race = || vec![stage("Race", 0, "10:00", json!({}))];
    let together = || vec![stage("Relay", 0, "10:00", json!({}))];
    // 3.6 and 12.10 of the World Championships, Appendix 7 of the European.
    let qualified = |series: &str, places: i64, distance: &str, limit: i64| {
        let mut config = json!({ "distance": distance, "overall": "finals", "heat_count": 3, "heat_split": "clubs", "finals_rule": "places",
                                 "final_places": places, "unplaced": "out", "time_limit_minutes": limit });
        if series == "woc" {
            config["final_countries"] = json!(60);
        }
        config
    };
    let heats_and_final = |days: i64, zero: &str| {
        vec![
            stage("Qualification", 0, "10:00", json!({ "kind": "qualification", "counts": false })),
            stage("Final", days, zero, json!({ "kind": "final" })),
        ]
    };
    let relay = |size: i64, distance: &str| {
        let mut config = json!({ "use_teams": "relay", "team_size": size, "line_up_minutes": 120 });
        if !distance.is_empty() {
            config["distance"] = json!(distance);
        }
        config
    };
    let mut out = vec![
        individual(
            "individual_one_round",
            "Egyfordulós verseny",
            "Egy forduló, egy eredmény.",
            register(),
            vec![stage("Verseny", 0, "10:00", json!({}))],
        ),
        individual(
            "individual_multi_day",
            "Többfordulós verseny",
            "Két vagy több forduló, egy vagy több napon, fordulónkénti és összetett eredménnyel.",
            register(),
            vec![stage("1. forduló", 0, "10:00", json!({})), stage("2. forduló", 1, "10:00", json!({}))],
        ),
        individual(
            "individual_qualification_final",
            "Selejtező és döntő",
            "Nevezés után futamokra osztjuk a kategóriákat, a döntők (A, B, C…) az eredményekből készülnek.",
            json!({ "registers": ["MTFSZ"], "overall": "finals" }),
            vec![
                stage("Selejtező", 0, "10:00", json!({ "kind": "qualification", "counts": false })),
                stage("Döntő", 0, "15:00", json!({ "kind": "final" })),
            ],
        ),
        individual(
            "individual_knockout_sprint",
            "Kieséses sprint",
            "Selejtező három futamban, utána hatfős negyeddöntők, elődöntők és a döntő, egy napon.",
            json!({ "registers": ["MTFSZ"], "overall": "finals", "distance": "sprint" }),
            vec![
                stage("Selejtező", 0, "10:00", json!({ "kind": "qualification", "counts": false })),
                stage("Negyeddöntő", 0, "14:00", json!({ "kind": "knockout" })),
                stage("Elődöntő", 0, "15:30", json!({ "kind": "knockout" })),
                stage("Döntő", 0, "16:30", json!({ "kind": "knockout" })),
            ],
        ),
        individual(
            "individual_mikrosprint",
            "Mikrosprint",
            "Selejtező és döntő egymást átfedve, rajtlista nélkül: az óra a rajtdobozban indul, a döntőben a hibás pont 30 másodperc.",
            json!({ "registers": ["MTFSZ"], "level": "club", "use_start_times": false, "use_maps": false, "several_runs": true, "rounds_overlap": true,
                    "distance": "sprint",
                    "columns": { "competitors": { "paid": "shown", "discounted": "shown", "fee_due": "shown" },
                                 "categories": { "fee_full": "shown", "fee_discounted": "shown" } } }),
            // The final an hour on, so that it is the second: a card's runs go to the stages in order.
            vec![stage("Selejtező", 0, "10:00", json!({})), stage("Döntő", 0, "11:00", json!({ "penalty_seconds": 30 }))],
        ),
        individual(
            "team_summed_times",
            "Csapatverseny, összesített",
            "Rajtidőkkel indul mindenki, a csapattagok ideje összeadódik. Az egyéni eredmény is megvan.",
            json!({ "registers": ["MTFSZ"], "use_teams": "sum", "team_individual": "yes" }),
            vec![stage("Verseny", 0, "10:00", json!({}))],
        ),
        individual(
            "relay_combinations",
            "Váltó",
            "A csapat tagjai egymás után futnak, kombinált pályákon. A bajnokságok kategóriái készen vannak.",
            json!({ "registers": ["MTFSZ"], "use_teams": "relay", "line_up_minutes": 120 }),
            vec![stage("Váltó", 0, "10:00", json!({}))],
        ),
        individual(
            "team_collecting_controls",
            "Pontbegyűjtő csapatverseny",
            "A csapat együtt indul, a szétosztható pontokat egymás között osztják el, az utolsó beérkező ideje számít.",
            json!({ "registers": ["MTFSZ"], "use_teams": "collect", "line_up_minutes": 120 }),
            vec![stage("Verseny", 0, "10:00", json!({}))],
        ),
        individual(
            "individual_training",
            "Edzőverseny",
            "Edzés vagy klubon belüli verseny, a versenyzőnyilvántartással, rajtlista nélkül: mindenki a saját dugókájával fut.",
            json!({ "registers": ["MTFSZ"], "level": "club", "use_start_times": false }),
            vec![stage("Verseny", 0, "10:00", json!({}))],
        ),
        individual(
            "individual_promotional",
            "Népszerűsítő verseny",
            "Iskolákban vagy a Tájfutás Világhetén rendezett verseny: kevés dugóka jár körbe a \
             futók között, és kiolvasáskor mondjuk meg, kié volt a futás.",
            json!({ "registers": [], "level": "club", "cards_tied": false, "use_start_times": false }),
            vec![stage("Verseny", 0, "10:00", json!({}))],
        ),
        // The championships of the Bajnoki rendszer (A.2), in its order.
        championship("uob", "individual_championship_uob", "Szenior Ultra Hosszútávú OB (UOB)", "Ultra hosszútáv a szenior kategóriáknak.", json!({ "distance": "ultra" }),
            vec![stage("Verseny", 0, "10:00", json!({}))]),
        championship("hob", "individual_championship_hob", "Hosszútávú OB (HOB)", "Egy forduló, hosszútáv.", json!({ "distance": "long" }),
            vec![stage("Verseny", 0, "10:00", json!({}))]),
        championship("kob", "individual_championship_kob", "Középtávú OB (KOB)", "Egy forduló, középtáv.", json!({ "distance": "middle" }),
            vec![stage("Verseny", 0, "10:00", json!({}))]),
        championship("eob", "individual_championship_eob", "Éjszakai OB (ÉOB)", "Egy forduló sötétben. A rajt idejét a naplementéhez kell igazítani.", json!({ "distance": "night" }),
            vec![stage("Verseny", 0, "20:00", json!({}))]),
        championship("rob", "individual_championship_rob", "Rövidtávú OB (ROB)", "Délelőtt selejtező, délután döntő. F70-től és N55-től a kategóriák egyből a döntőt futják.", json!({ "distance": "sprint", "overall": "finals" }),
            vec![
                stage("Selejtező", 0, "10:00", json!({ "kind": "qualification", "counts": false })),
                stage("Döntő", 0, "15:00", json!({ "kind": "final" })),
            ]),
        championship("ocsb", "team_championship_ocsb", "Csapatbajnokság (OCSB)", "Tömegrajt, az 1., 2. és 3. futóknak külön pályával, az idők összeadódnak, csak csapateredménnyel.",
            json!({ "use_teams": "sum", "team_courses": "own", "team_individual": "no", "line_up_minutes": 120 }),
            vec![stage("Verseny", 0, "10:00", json!({}))]),
        championship("ovb", "relay_championship_ovb", "Váltóbajnokság (OVB)", "Háromfős váltók, kombinált pályákon.",
            json!({ "use_teams": "relay", "line_up_minutes": 120 }), vec![stage("Váltó", 0, "10:00", json!({}))]),
        championship("oevb", "relay_championship_oevb", "Egyesületi Váltóbajnokság (OEVB)", "Öt-, négy- és háromfős váltók, a korcsoportok megadott futóhelyeken.",
            json!({ "use_teams": "relay", "team_size": 5, "team_courses": "own", "line_up_minutes": 120 }), vec![stage("Váltó", 0, "10:00", json!({}))]),
        championship("pcsb", "team_championship_pcsb", "Pontbegyűjtő Csapatbajnokság (PCSB)", "A csapat együtt indul, a szétosztható pontokat egymás között osztják el.",
            json!({ "use_teams": "collect", "line_up_minutes": 120 }), vec![stage("Verseny", 0, "10:00", json!({}))]),
        championship("orvb", "relay_championship_orvb", "Rövidtávú Váltóbajnokság (ORVB)", "Sprint váltó: nő, férfi, férfi, nő; a szenioroknál háromfős.",
            json!({ "use_teams": "relay", "team_size": 4, "team_courses": "own", "line_up_minutes": 120, "distance": "sprint" }), vec![stage("Váltó", 0, "10:00", json!({}))]),
        championship("od", "individual_championship_od", "Országos Diákolimpia (OD)", "Első nap rövidtáv, második nap rövidített táv. A Diák Váltó külön verseny.", json!({ "overall": "none" }),
            vec![stage("1. nap", 0, "10:00", json!({ "distance": "sprint" })), stage("2. nap", 1, "10:00", json!({ "distance": "shortened" }))]),
        // The one race of a county the rulebook describes (A.8): any distance, this one suggested first.
        Preset {
            championship: Some("county_od".into()),
            categories: classes_of("county_od", false),
            ..individual(
                "individual_championship_county_od",
                "Megyei diákolimpia",
                "Egy forduló, rövidített táv, a diákolimpia korcsoportjaival. Másik távval is rendezhető.",
                json!({ "registers": ["MTFSZ"], "level": "unranked", "distance": "shortened" }),
                vec![stage("Verseny", 0, "10:00", json!({}))],
            )
        },
    ];
    // **The IOF's championships** (3.2, 3.5, 3.7, Appendix 7 and 8), a competition for each race. The
    // longest times are the World Championships' (23.12), which the European keep to.
    out.extend([
        iof("eyoc", "sprint", "EYOC sprint", "European Youth Championships: one race, a minute apart.", json!({ "distance": "sprint" }), race()),
        iof("eyoc", "long", "EYOC long distance", "European Youth Championships: one race, two minutes apart.", json!({ "distance": "long" }), race()),
        iof("eyoc", "relay", "EYOC relay", "European Youth Championships: national teams of three.", relay(3, ""), together()),
        iof("jwoc", "sprint", "JWOC sprint", "Junior World Championships: one race, a minute apart.", json!({ "distance": "sprint" }), race()),
        iof("jwoc", "middle", "JWOC middle distance", "Junior World Championships: one race, two minutes apart.", json!({ "distance": "middle" }), race()),
        iof("jwoc", "long", "JWOC long distance", "Junior World Championships: one race, two minutes apart.", json!({ "distance": "long" }), race()),
        iof("jwoc", "relay", "JWOC relay", "Junior World Championships: teams of three.", relay(3, ""), together()),
        iof("jwoc", "sprint_relay", "JWOC sprint relay", "Junior World Championships: teams of four, a woman first and last.", relay(4, "sprint"), together()),
    ]);
    for (series, short, long) in [("eoc", "EOC", "European Championships"), ("woc", "WOC", "World Championships")] {
        let middle = if series == "eoc" { 20 } else { 15 };
        out.extend([
            iof(series, "sprint", &format!("{short} sprint"), &format!("{long}: three heats, the first 15 of each in the final."), qualified(series, 15, "sprint", 50), heats_and_final(0, "15:00")),
            iof(series, "knockout", &format!("{short} knock-out sprint"), &format!("{long}: three heats, then heats of six."),
                json!({ "distance": "sprint", "overall": "finals", "time_limit_minutes": 15 }),
                vec![
                    stage("Qualification", 0, "10:00", json!({ "kind": "qualification", "counts": false, "time_limit_minutes": 30 })),
                    stage("Quarter-finals", 0, "14:00", json!({ "kind": "knockout" })),
                    stage("Semi-finals", 0, "15:30", json!({ "kind": "knockout" })),
                    stage("Final", 0, "16:30", json!({ "kind": "knockout" })),
                ]),
            iof(series, "middle", &format!("{short} middle distance"), &format!("{long}: three heats, the first {middle} of each in the final."), qualified(series, middle, "middle", 90),
                heats_and_final(if series == "woc" { 3 } else { 1 }, "10:00")),
            iof(series, "long", &format!("{short} long distance"), &format!("{long}: one race, three minutes apart."), json!({ "distance": "long", "time_limit_minutes": 240 }), race()),
            iof(series, "relay", &format!("{short} relay"), &format!("{long}: teams of three."), relay(3, ""), together()),
            iof(series, "sprint_relay", &format!("{short} sprint relay"), &format!("{long}: teams of four, a woman first and last."), relay(4, "sprint"), together()),
        ]);
    }
    out.extend([
        iof("wmoc", "sprint", "WMOC sprint", "World Masters Championships: heats of 80 at most, and finals from A down.", json!({ "distance": "sprint", "overall": "finals" }), heats_and_final(1, "10:00")),
        iof("wmoc", "forest", "WMOC middle and long distance", "World Masters Championships: one qualification for both, and runners move between the finals from the middle to the long.",
            json!({ "overall": "none" }),
            vec![
                stage("Qualification", 0, "10:00", json!({ "kind": "qualification", "counts": false, "distance": "middle" })),
                stage("Middle final", 1, "10:00", json!({ "kind": "final", "distance": "middle" })),
                stage("Long final", 3, "10:00", json!({ "kind": "final", "distance": "long", "finals_from": "final" })),
            ]),
    ]);
    out
}

/// A championship's categories by name; `side`, with those usually run beside it after them.
fn classes_of(championship: &str, side: bool) -> Vec<String> {
    let documents = steel_formats::format("multiday").map(|f| f.championship_documents(championship, &[], side)).unwrap_or_default();
    documents.iter().filter(|(to, _)| *to == "categories").filter_map(|(_, c)| c["name"].as_str().map(str::to_owned)).collect()
}

impl Preset {
    fn into_championship(self, which: String) -> Self {
        Self { championship: Some(which), ..self }
    }
}

/// Every preset: the starting ones in their own order, then the deployment's by name, the empty
/// one last. A starting preset is written the first time a build brings it — the sentinel holds
/// the ids already brought, so one an administrator deleted does not return.
pub async fn list(core: &Core) -> Result<Vec<Preset>> {
    let mut brought: Vec<String> = match core.get::<Value>(NAMESPACE, SEEDED).await? {
        Some(Value::Array(ids)) => ids.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        // From when there were two, and the sentinel said only that they had been written.
        Some(_) => vec!["official_hungarian".into(), "matrix".into()],
        None => Vec::new(),
    };
    // Under the new id as well as the old: one brought and deleted under the old stays deleted, and
    // a build from before the new ids, still running beside this one, does not bring the old back.
    for (old, new) in RENAMED {
        if brought.iter().any(|id| id == old) && !brought.iter().any(|id| id == new) {
            brought.push(new.to_owned());
        }
        let Some(held) = core.get::<Value>(NAMESPACE, old).await? else { continue };
        let actor = Actor::system().context("rename_starting_preset");
        if core.get::<Value>(NAMESPACE, new).await?.is_none() {
            let mut held = held;
            held["id"] = json!(new);
            core.set(NAMESPACE, &new.to_owned(), &held, actor.clone()).await?;
        }
        core.delete(NAMESPACE, old, actor).await?;
    }
    let new: Vec<Preset> = starting().into_iter().filter(|p| !brought.contains(&p.id)).collect();
    if !new.is_empty() {
        let mut ids = brought;
        for preset in new {
            // One of a deployment's own by that id is left as it is.
            if core.get::<Value>(NAMESPACE, &preset.id).await?.is_none() {
                core.set(NAMESPACE, &preset.id.clone(), &preset, Actor::system().context("seed_preset")).await?;
            }
            ids.push(preset.id);
        }
        core.set_untracked(NAMESPACE, SEEDED, &json!(ids)).await?;
    }
    let mut out: Vec<Preset> = core
        .get_by_prefix::<Value>(NAMESPACE, "", "$")
        .await?
        .into_iter()
        .filter(|(key, _)| !key.ends_with(SEEDED))
        .filter_map(|(_, doc)| serde_json::from_value(doc).ok())
        .collect();
    // A starting preset nobody has edited (`updated_at` still empty) follows this build's
    // version of it, so renaming or retuning one reaches deployments that already have it.
    // One somebody saved is theirs and is left alone.
    for stored in &mut out {
        if !stored.updated_at.is_empty() {
            continue;
        }
        if let Some(current) = starting().into_iter().find(|p| p.id == stored.id)
            && current != *stored
        {
            core.set(NAMESPACE, &current.id.clone(), &current, Actor::system().context("update_starting_preset"))
                .await?;
            *stored = current;
        }
    }
    let order = starting();
    let place = |p: &Preset| order.iter().position(|s| s.id == p.id).unwrap_or(order.len());
    out.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.name.cmp(&b.name)));
    out.push(empty());
    Ok(out)
}

/// The presets somebody may use: the deployment's, and those of the organisations they are in.
pub async fn list_for(core: &Core, orgs: &crate::org::OrgStore, uid: &str) -> Result<Vec<Preset>> {
    let mut all = list(core).await?;
    if all.iter().any(|p| p.org.is_some()) {
        let mine: Vec<String> = orgs.list_for_user(uid).await?.into_iter().map(|(org, _)| org.id).collect();
        all.retain(|p| p.org.as_ref().is_none_or(|org| mine.contains(org)));
    }
    Ok(all)
}

/// Keeps a competition's settings and rounds as a template of an organisation. One of that name it
/// has already is replaced: saving again is how a template is corrected.
pub async fn save_for_org(core: &Core, org: &str, mut preset: Preset, actor: &Actor) -> Result<Preset> {
    let name = preset.name.trim().to_lowercase();
    let held = list(core).await?.into_iter().find(|p| p.org.as_deref() == Some(org) && p.name.trim().to_lowercase() == name);
    preset.id = held.map(|p| p.id).unwrap_or_else(|| format!("org_{}", uuid::Uuid::new_v4().simple()));
    preset.org = Some(org.to_owned());
    preset.stages.get_or_insert_default();
    save(core, preset, actor).await
}

pub async fn get(core: &Core, id: &str) -> Result<Option<Preset>> {
    let id = canonical(id);
    Ok(list(core).await?.into_iter().find(|p| p.id == id))
}

/// Writes one, its settings narrowed to what the schema calls settings and checked against it.
pub async fn save(core: &Core, mut preset: Preset, actor: &Actor) -> Result<Preset> {
    if preset.id == EMPTY {
        bail!("the empty preset is only a name and cannot be changed");
    }
    if !steel_formats::is_ident(&preset.id) {
        bail!("a preset id is lowercase letters, digits and _");
    }
    if preset.name.trim().is_empty() {
        bail!("a preset needs a name");
    }
    preset.name = preset.name.trim().to_owned();
    preset.config = settings_of(&preset.plugin_id, &preset.schema_id, &Value::Object(preset.config))?;
    preset.updated_at = steel_core::now_ts();
    // Not mentioned is not changed: a form that edits settings says nothing of the rounds.
    if let Some(held) = get(core, &preset.id).await? {
        preset.stages = preset.stages.or(held.stages);
        preset.championship = held.championship;
        preset.series = held.series;
        preset.side_categories = held.side_categories;
        preset.categories = held.categories;
    }
    core.set(NAMESPACE, &preset.id.clone(), &preset, actor.context("save_preset")).await?;
    Ok(preset)
}

pub async fn delete(core: &Core, id: &str, actor: &Actor) -> Result<()> {
    let id = canonical(id);
    if id == EMPTY {
        bail!("the empty preset cannot be deleted");
    }
    list(core).await?;
    core.delete(NAMESPACE, id, actor.context("delete_preset")).await?;
    Ok(())
}

/// The answers among `config` that are settings of that schema — not asked only at creation, not
/// a generated seed — coerced as the schema declares them. Absent answers stay absent.
pub fn settings_of(plugin_id: &str, schema_id: &str, config: &Value) -> Result<Map<String, Value>> {
    let Some(schema) = crate::format_host::native(plugin_id).and_then(|f| f.schema(schema_id)) else {
        bail!("this build has no {plugin_id}/{schema_id} schema");
    };
    let given = config.as_object().cloned().unwrap_or_default();
    let settable = steel_formats::EventSchema {
        config: schema
            .config
            .iter()
            .filter(|f| !f.creation_only && !f.generated && given.contains_key(&f.key))
            .cloned()
            .map(|mut f| {
                f.required = false;
                f.default = None;
                f
            })
            .collect(),
        ..schema.clone()
    };
    settable.coerce_config(config)
}
