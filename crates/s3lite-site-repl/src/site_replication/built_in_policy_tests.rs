//! A site replication add sends every policy of the first site to its peers, the built-in ones included. A peer keeps the
//! built-in ones off its drives, because the original server cannot load an IAM that holds this server's definitions.
use super::world_tests::{World, reader_policy, world_with_peer};
use crate::pkg::policy::DEFAULT_POLICIES;
use crate::{GLOBAL_CONTEXT, read_config};
use s3lite_time::Timestamp;

async fn is_stored(world: &World, name: &str) -> bool {
    let path = format!("config/iam/policies/{name}/policy.json");
    read_config(&GLOBAL_CONTEXT, &world.layer, &path).await.is_ok()
}

#[tokio::test]
async fn a_built_in_policy_a_peer_sends_is_not_written_to_the_drives() {
    let (world, _peer) = world_with_peer().await;
    for canned in DEFAULT_POLICIES.iter() {
        let sent = serde_json::from_slice(&serde_json::to_vec(&canned.definition).unwrap()).unwrap();
        world.site.peer_add_policy_handler(&canned.name, Some(sent), Timestamp::now()).await.unwrap();
        assert!(!is_stored(&world, &canned.name).await, "{} was written", canned.name);
    }
}

#[tokio::test]
async fn another_definition_under_the_name_of_a_built_in_policy_is_written_to_the_drives() {
    let (world, _peer) = world_with_peer().await;
    world.site.peer_add_policy_handler("consoleAdmin", Some(reader_policy()), Timestamp::now()).await.unwrap();
    assert!(is_stored(&world, "consoleAdmin").await);
}
