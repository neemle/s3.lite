//! A site replication add sends every policy of the first site to its peers, the built-in ones included, and a peer writes
//! them. The original server cannot load any identity beside a policy document that names S3 Tables resources, so on the
//! volume it shares the stored document leaves those out, while this server keeps reading its whole definition.
use super::world_tests::{World, reader_policy, world_with_peer};
use crate::pkg::policy::{DEFAULT_POLICIES, Policy};
use crate::{GLOBAL_CONTEXT, read_config};
use s3lite_time::Timestamp;

/// The stored `consoleAdmin`, `tablesAdmin` and so on, as the drives hold it.
async fn stored(world: &World, name: &str) -> serde_json::Value {
    let path = format!("config/iam/policies/{name}/policy.json");
    let data = read_config(&GLOBAL_CONTEXT, &world.layer, &path).await.expect("the policy is on the drives");
    serde_json::from_slice(&data).expect("a JSON document")
}

/// The policy of that name once the policies are read from the drives again.
async fn reloaded(world: &World, name: &str) -> Policy {
    let mut docs = world.iam.list_policy_docs(&GLOBAL_CONTEXT, "").await.expect("the policies are read");
    docs.remove(name).expect("the policy is there").policy
}

#[tokio::test]
async fn a_stored_built_in_policy_names_nothing_the_original_rejects_and_is_read_whole() {
    let (world, _peer) = world_with_peer().await;
    for canned in DEFAULT_POLICIES.iter() {
        let sent = Some(canned.definition.clone());
        world.site.peer_add_policy_handler(&canned.name, sent, Timestamp::default()).await.unwrap();
        let written = stored(&world, &canned.name).await["Policy"].to_string();
        assert!(!written.contains("s3tables"), "{}: {written}", canned.name);
        assert_eq!(reloaded(&world, &canned.name).await, canned.definition, "{}", canned.name);
    }
}

#[tokio::test]
async fn a_policy_of_an_administrator_is_stored_as_it_is() {
    let (world, _peer) = world_with_peer().await;
    world.site.peer_add_policy_handler("readers", Some(reader_policy()), Timestamp::now()).await.unwrap();
    let written = stored(&world, "readers").await;
    assert_eq!(written["Policy"], serde_json::to_value(reader_policy()).unwrap());
    assert!(written.get("FullPolicy").is_none(), "{written}");
}
