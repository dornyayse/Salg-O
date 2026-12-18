//! Store-level RBAC tests: who ends up with which role, and the invariants that stop
//! an event becoming unadministrable.
//!
//! The HTTP guards are thin wrappers over `Role::can_*` and these store rules, so this
//! is where the behaviour worth protecting lives.

use tempfile::TempDir;

use crate::{Actor, Event, EventStore, Role};
use steel_core::Core;

/// The actor these store-level tests write as. Which uid it is does not matter here —
/// what the trail records is covered in `audit`'s own tests — but it has to be *someone*,
/// which is the point of the argument.
fn acting() -> Actor {
    Actor::user("test-actor")
}

fn store() -> (EventStore, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("events.redb")).unwrap();
    (EventStore::new(core), dir)
}

#[tokio::test]
async fn creator_becomes_owner() {
    let (store, _dir) = store();
    let ev = store.create_owned_by("Alpha Cup", "uid-a", &acting()).await.unwrap();

    assert_eq!(ev.role_of("uid-a"), Some(Role::Owner));
    assert_eq!(ev.role_of("uid-b"), None);
}

#[tokio::test]
async fn list_returns_only_events_the_user_belongs_to() {
    let (store, _dir) = store();
    let a = store.create_owned_by("A", "uid-a", &acting()).await.unwrap();
    let b = store.create_owned_by("B", "uid-b", &acting()).await.unwrap();
    store.set_member(&b.id, "uid-a", Role::Viewer, &acting()).await.unwrap();
    // An event uid-a has nothing to do with.
    store.create_owned_by("C", "uid-c", &acting()).await.unwrap();

    let mut mine = store.list_for_user("uid-a").await.unwrap();
    mine.sort_by(|(x, _), (y, _)| x.name.cmp(&y.name));

    let seen: Vec<(String, Role)> =
        mine.into_iter().map(|(ev, role)| (ev.name, role)).collect();
    assert_eq!(
        seen,
        vec![("A".to_owned(), Role::Owner), ("B".to_owned(), Role::Viewer)]
    );

    // And the owner of the third event does not see the others.
    assert_eq!(store.list_for_user("uid-c").await.unwrap().len(), 1);
    assert_eq!(store.list_for_user("nobody").await.unwrap().len(), 0);
    assert_eq!(a.role_of("uid-c"), None);
}

#[tokio::test]
async fn roles_can_be_granted_and_changed() {
    let (store, _dir) = store();
    let ev = store.create_owned_by("Relay", "owner", &acting()).await.unwrap();

    let ev = store.set_member(&ev.id, "helper", Role::Timekeeper, &acting()).await.unwrap();
    assert_eq!(ev.role_of("helper"), Some(Role::Timekeeper));

    let ev = store.set_member(&ev.id, "helper", Role::Manager, &acting()).await.unwrap();
    assert_eq!(ev.role_of("helper"), Some(Role::Manager));

    // Persisted, not just returned.
    let reread = store.get(&ev.id).await.unwrap().unwrap();
    assert_eq!(reread.role_of("helper"), Some(Role::Manager));
}

#[tokio::test]
async fn members_can_be_removed() {
    let (store, _dir) = store();
    let ev = store.create_owned_by("Relay", "owner", &acting()).await.unwrap();
    let ev = store.set_member(&ev.id, "helper", Role::Viewer, &acting()).await.unwrap();

    let ev = store.remove_member(&ev.id, "helper", &acting()).await.unwrap();
    assert_eq!(ev.role_of("helper"), None);

    // Removing a non-member is a no-op rather than an error.
    let ev = store.remove_member(&ev.id, "stranger", &acting()).await.unwrap();
    assert_eq!(ev.role_of("owner"), Some(Role::Owner));
}

#[tokio::test]
async fn last_owner_cannot_be_demoted_or_removed() {
    let (store, _dir) = store();
    let ev = store.create_owned_by("Champs", "owner", &acting()).await.unwrap();
    store.set_member(&ev.id, "helper", Role::Manager, &acting()).await.unwrap();

    // A manager is not a second owner, so the owner is still the last one.
    assert!(store.set_member(&ev.id, "owner", Role::Manager, &acting()).await.is_err());
    assert!(store.remove_member(&ev.id, "owner", &acting()).await.is_err());

    let reread = store.get(&ev.id).await.unwrap().unwrap();
    assert_eq!(reread.role_of("owner"), Some(Role::Owner));
}

#[tokio::test]
async fn owner_can_step_down_once_another_owner_exists() {
    let (store, _dir) = store();
    let ev = store.create_owned_by("Champs", "first", &acting()).await.unwrap();
    store.set_member(&ev.id, "second", Role::Owner, &acting()).await.unwrap();

    let ev = store.set_member(&ev.id, "first", Role::Viewer, &acting()).await.unwrap();
    assert_eq!(ev.role_of("first"), Some(Role::Viewer));
    assert_eq!(ev.role_of("second"), Some(Role::Owner));
    assert_eq!(ev.owner_count(), 1);
}

#[tokio::test]
async fn rename_keeps_membership_and_slug() {
    let (store, _dir) = store();
    let ev = store.create_owned_by("Old Name", "owner", &acting()).await.unwrap();
    let original_slug = ev.slug.clone();

    let renamed = store.rename(&ev.id, "New Name", &acting()).await.unwrap();
    assert_eq!(renamed.name, "New Name");
    // The slug carries the id and is a stable handle, so renaming does not move it.
    assert_eq!(renamed.slug, original_slug);
    assert_eq!(renamed.role_of("owner"), Some(Role::Owner));

    let reread = store.get(&ev.id).await.unwrap().unwrap();
    assert_eq!(reread.name, "New Name");
    assert_eq!(reread.role_of("owner"), Some(Role::Owner));
}

#[tokio::test]
async fn events_stored_before_rbac_still_load() {
    // `members` is `#[serde(default)]`, so a document written before RBAC existed
    // deserialises as an event nobody is a member of.
    let legacy = serde_json::json!({
        "id": "abc123",
        "name": "Legacy",
        "slug": "legacy-abc123",
    });
    let event: Event = serde_json::from_value(legacy).unwrap();
    assert!(event.members.is_empty());
    assert_eq!(event.role_of("anyone"), None);
}
