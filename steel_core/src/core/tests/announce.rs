//! `Core::changes`: a tracked write is announced once it has committed, and only then.
use super::*;
use serde_json::json;

#[cfg(feature = "local")]
#[tokio::test]
async fn a_committed_write_is_announced_by_its_namespace() {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(dir.path().join("t.redb")).unwrap();
    let mut changes = core.changes();

    core.set("race-1:si_readout", "r1", &json!({ "card": 1 }), json!({})).await.unwrap();
    assert_eq!(&*changes.recv().await.unwrap(), "race-1:si_readout");
    // And the value is there to be read by whoever was told.
    assert_eq!(core.get::<serde_json::Value>("race-1:si_readout", "r1").await.unwrap(), Some(json!({ "card": 1 })));

    // A read-modify-write and a batch say so too; an untracked write is machinery, not news.
    core.mset("race-1:plugin:multiday:stages", &[("s1", "$", json!({ "id": "s1" }))], json!({})).await.unwrap();
    assert_eq!(&*changes.recv().await.unwrap(), "race-1:plugin:multiday:stages");
    core.set_untracked("race-1:_jobs", "j1", &json!({})).await.unwrap();
    core.delete("race-1:si_readout", "r1", json!({})).await.unwrap();
    assert_eq!(&*changes.recv().await.unwrap(), "race-1:si_readout");
}
