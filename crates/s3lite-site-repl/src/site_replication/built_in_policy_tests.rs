//! A site replication add sends every policy of the first site to its peers, the built-in ones included. A peer keeps the
//! built-in ones off its drives, because the original server cannot load an IAM that holds this server's definitions.
use super::world_tests::{World, reader_policy, world_with_peer};
use crate::pkg::policy::{DEFAULT_POLICIES, Policy};
use crate::{AuthCtx, GLOBAL_CONTEXT, read_config};
use s3lite_time::Timestamp;
use tokio::task::JoinHandle;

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

fn built_in(name: &str) -> Policy {
    DEFAULT_POLICIES.iter().find(|canned| canned.name == name).expect("a built-in policy").definition.clone()
}

/// A peer sends `policy` as `consoleAdmin`, changed `secs` after a fixed moment.
fn send(world: &World, policy: Policy, secs: i64) -> JoinHandle<()> {
    let site = world.site.clone();
    let at = Timestamp::from_secs_nanos(1_700_000_000 + secs, 0);
    tokio::spawn(async move { site.peer_add_policy_handler("consoleAdmin", Some(policy), at).await.unwrap() })
}

/// The `consoleAdmin` in effect once the policies are read from the drives again.
async fn reloaded(world: &World) -> Policy {
    let mut docs = world.iam.list_policy_docs(&GLOBAL_CONTEXT, "").await.expect("the policies are read");
    docs.remove("consoleAdmin").expect("the policy is there").policy
}

#[tokio::test]
async fn a_reset_to_the_built_in_policy_removes_an_older_override() {
    let (world, _peer) = world_with_peer().await;
    send(&world, reader_policy(), 10).await.unwrap();
    send(&world, built_in("consoleAdmin"), 20).await.unwrap();
    assert_eq!(reloaded(&world).await, built_in("consoleAdmin"));
    assert!(!is_stored(&world, "consoleAdmin").await);
}

#[tokio::test]
async fn an_override_older_than_a_reset_to_the_built_in_policy_does_not_return() {
    let (world, _peer) = world_with_peer().await;
    send(&world, built_in("consoleAdmin"), 20).await.unwrap();
    send(&world, reader_policy(), 10).await.unwrap();
    assert_eq!(reloaded(&world).await, built_in("consoleAdmin"));
    send(&world, reader_policy(), 30).await.unwrap();
    assert_eq!(reloaded(&world).await, reader_policy(), "a later override is taken");
}

#[tokio::test]
async fn a_reset_that_arrives_while_an_older_override_is_being_saved_wins() {
    let (world, _peer) = world_with_peer().await;
    let record = "config/iam/policies/consoleAdmin/policy.json.revision-lock";
    let lock = world.layer.new_ns_lock(world.layer.sys_dirs().meta(), &[record]);
    let held = lock.get_lock(&GLOBAL_CONTEXT, &AuthCtx::of(world.app).infra.operation_timeout).await.unwrap();
    let older = send(&world, reader_policy(), 10);
    settle().await;
    assert!(!older.is_finished(), "the save waits for the record");
    let newer = send(&world, built_in("consoleAdmin"), 20);
    settle().await;
    lock.unlock_exclusive(held);
    older.await.unwrap();
    newer.await.unwrap();
    assert_eq!(reloaded(&world).await, built_in("consoleAdmin"));
}

async fn settle() {
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_built_in_policy_nobody_changed_does_not_displace_an_override() {
    let (world, _peer) = world_with_peer().await;
    send(&world, reader_policy(), 10).await.unwrap();
    let unchanged = Some(built_in("consoleAdmin"));
    world.site.peer_add_policy_handler("consoleAdmin", unchanged, Timestamp::default()).await.unwrap();
    assert_eq!(reloaded(&world).await, reader_policy());
}
