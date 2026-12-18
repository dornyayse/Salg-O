//! Fills a development Redis with mock organisations and the people in them.
//!
//!     cargo run -p steel_online --example seed_dev            # add what is missing
//!     cargo run -p steel_online --example seed_dev -- --reset # remove it all again
//!
//! Written through `OrgStore` and the `users` namespace, the same code the server uses, so
//! the keys are the real ones. Every mock uid starts `mock-` and every mock club is named
//! in the list below; running it twice adds nothing, and `--reset` removes only those.
//!
//! One real account is woven in so the directory has something to show the person looking
//! at it: `STEEL_SEED_UID` / `STEEL_SEED_EMAIL`, defaulting to the shared test account.
//! It is never created or deleted here, only given roles — a uid steel has not seen yet
//! simply has no name until it signs in.

use anyhow::Context;
use serde_json::json;
use steel_core::Core;
use steel_event::{OrgRole, OrgStore, UserProfile, Visibility, USERS_NAMESPACE};

const PEOPLE: &[&str] = &[
    "Kovács Anna", "Nagy Bence", "Szabó Csilla", "Tóth Dániel", "Horváth Eszter",
    "Varga Ferenc", "Kiss Gabriella", "Molnár Hunor", "Németh Ildikó", "Farkas János",
    "Balogh Katalin", "Papp Levente", "Takács Márta", "Juhász Norbert", "Lakatos Orsolya",
    "Mészáros Péter", "Oláh Réka", "Simon Sándor", "Rácz Tímea", "Fekete Viktor",
    "Emma Lindqvist", "Jonas Berg", "Sofie Hansen", "Matteo Rossi", "Clara Novak",
    "Tom Archer", "Aino Virtanen", "Lukas Müller", "Ines Duarte", "Piotr Wiśniewski",
];

/// Name, whether it is public, and how many mock people belong to it.
const CLUBS: &[(&str, bool, usize)] = &[
    ("Budapesti Tájfutó Klub", true, 14),
    ("Mátrai Tájékozódási Futó Egyesület", true, 9),
    ("Pécsi Erdei Futók", true, 7),
    ("Bükki Szarvasok TE", true, 11),
    ("Szegedi Térképolvasók", true, 5),
    ("Győri Kompasz SE", true, 8),
    ("Debreceni Hajdú Tájfutók", true, 6),
    ("Balatoni Szél Tájfutó Klub", true, 10),
    ("Soproni Erdészeti TK", true, 4),
    ("Egri Várfutók", true, 6),
    ("Zalai Dombok OK", true, 3),
    ("Veszprémi Bakony Tájfutók", true, 9),
    ("Kecskeméti Homok SE", true, 5),
    ("Miskolci Avas Tájfutó Egyesület", true, 7),
    ("Nyírségi Nyírfák", true, 2),
    ("Szombathelyi Kőszegi-hegység TK", true, 6),
    ("Tatai Öreg-tó Futók", true, 4),
    ("Visegrádi Hegyek SE", true, 12),
    ("Nordic Forest Runners", true, 8),
    ("Alpine Orienteering Club", true, 5),
    ("Danube Valley OC", true, 7),
    ("Club d'Orientation de Lyon", true, 3),
    ("Kalevan Rasti Friends", true, 6),
    ("Student Orienteers Budapest", true, 15),
    ("Veterán Tájfutók Baráti Köre", true, 9),
    ("Iskolai Tájfutó Szakkör", true, 4),
    ("Rajtbíró Munkacsoport", false, 5),
    ("Versenyszervező Iroda", false, 6),
    ("Pályakitűzők Céhe", false, 3),
];

fn mock_uid(i: usize) -> String {
    format!("mock-{:02}", i + 1)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let url = std::env::var("STEEL_ONLINE_REDIS_URL").unwrap_or_else(|_| "redis://127.0.0.1:6379".into());
    let core = Core::connect(&url).await.context("connecting to Redis")?;
    let orgs = OrgStore::new(core.clone());
    let me = std::env::var("STEEL_SEED_UID").unwrap_or_else(|_| "Uv6pzgzI5jX5ERxmiwGTnWCffap1".into());
    let my_email = std::env::var("STEEL_SEED_EMAIL").unwrap_or_else(|_| "dev@example.com".into());

    let existing = orgs.all().await?;
    let is_mock = |name: &str| CLUBS.iter().any(|(n, _, _)| *n == name);

    if std::env::args().any(|a| a == "--reset") {
        let mut removed = 0;
        for org in existing.iter().filter(|o| is_mock(&o.name)) {
            orgs.delete(&org.id).await?;
            removed += 1;
        }
        for i in 0..PEOPLE.len() {
            core.delete(USERS_NAMESPACE, &mock_uid(i), json!({ "op": "seed_dev_reset" })).await?;
        }
        println!("removed {removed} mock organisations and {} mock people", PEOPLE.len());
        return Ok(());
    }

    let now = "2026-10-01T09:00:00+00:00".to_owned();
    for (i, name) in PEOPLE.iter().enumerate() {
        let uid = mock_uid(i);
        let profile = UserProfile {
            email: Some(format!("{uid}@example.test")),
            email_verified: true,
            name: Some((*name).to_owned()),
            picture: None,
            first_seen: now.clone(),
            last_seen: now.clone(),
            never_signed_in: false,
            uid: uid.clone(),
        };
        core.set(USERS_NAMESPACE, &uid, &profile, json!({ "op": "seed_dev" })).await?;
    }

    let mut created = 0;
    for (c, (name, public, size)) in CLUBS.iter().enumerate() {
        if existing.iter().any(|o| o.name == *name) {
            continue;
        }
        let visibility = if *public { Visibility::Public } else { Visibility::Private };
        // Owners rotate through the people, and each club takes the next `size` after its
        // owner, so memberships overlap the way they do between real clubs.
        let owner = c % PEOPLE.len();
        let org = orgs.create(name, visibility, &mock_uid(owner)).await?;
        for k in 1..*size {
            let who = (owner + k * 7) % PEOPLE.len();
            let role = match k {
                1 => OrgRole::Admin,
                2 | 3 => OrgRole::Staff,
                _ => OrgRole::Member,
            };
            orgs.set_member(&org.id, &mock_uid(who), role).await?;
        }

        // The real account, in a spread of roles and states.
        match c {
            0 | 26 => {
                orgs.set_member(&org.id, &me, OrgRole::Owner).await?;
            }
            3 => {
                orgs.set_member(&org.id, &me, OrgRole::Admin).await?;
            }
            7 | 23 => {
                orgs.set_member(&org.id, &me, OrgRole::Staff).await?;
            }
            17 => {
                orgs.set_member(&org.id, &me, OrgRole::Member).await?;
            }
            27 => {
                orgs.invite(&org.id, &my_email, OrgRole::Staff, &mock_uid(owner)).await?;
            }
            5 => {
                orgs.request_join(&org.id, &me, Some(&my_email)).await?;
            }
            _ => {}
        }
        // Somebody waiting at the door of the clubs the real account can let them in to.
        if matches!(c, 0 | 3 | 26) {
            for k in [20, 24] {
                let who = (owner + k) % PEOPLE.len();
                if org.role_of(&mock_uid(who)).is_none() {
                    let email = format!("{}@example.test", mock_uid(who));
                    let _ = orgs.request_join(&org.id, &mock_uid(who), Some(&email)).await;
                }
            }
            let _ = orgs
                .invite(&org.id, &format!("newcomer{c}@example.test"), OrgRole::Member, &me)
                .await;
        }
        created += 1;
    }

    println!(
        "{} mock people, {created} new organisations ({} already there); {me} is woven in",
        PEOPLE.len(),
        CLUBS.len() - created,
    );
    Ok(())
}
