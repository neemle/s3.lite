//! The replication of a bucket towards a peer, set up by the site: the rule that exists already, a target that has to be made
//! current with the mode and the bandwidth of the peer, and every step the registry or the bucket metadata can refuse.
use super::world_tests::*;
use crate::internal::bucket::replication as sreplication;
use crate::admin_types;
use s3lite_time::Timestamp;

const BUCKET: &str = "photos";

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn arn() -> String {
    format!("arn:s3lite:replication::west:{BUCKET}")
}

/// A group whose peer is already replicated to: the rule of the peer in the bucket configuration and the target it points to.
async fn replicating_to_dublin() -> (World, String) {
    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, Timestamp::from_secs_nanos(1_700_000_000, 0));
    let host = world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint.trim_start_matches("http://").to_string();
    world.targets.hold(BUCKET, admin_types::BucketTarget { source_bucket: BUCKET.into(), target_bucket: BUCKET.into(), endpoint: host.clone(), type_: admin_types::REPLICATION_SERVICE, arn: arn(), deployment_id: "west".into(), ..Default::default() });
    let rule = sreplication::Rule { id: "site-repl-west".into(), destination: sreplication::Destination { bucket: arn(), arn: arn(), ..Default::default() }, ..Default::default() };
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Config(sreplication::Config { rules: vec![rule], ..Default::default() }));
    (world, host)
}

async fn configure(world: &World) -> crate::prelude::Result<()> {
    world.site.peer_bucket_configure_repl_handler(repl_of(world), BUCKET).await
}

#[tokio::test]
async fn a_replication_configuration_that_cannot_be_read_stops_the_setup() {
    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, Timestamp::from_secs_nanos(1_700_000_000, 0));
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Failing);
    assert!(configure(&world).await.is_err());
    assert!(world.targets.set_calls().is_empty());
}

#[tokio::test]
async fn a_target_that_is_current_is_left_and_one_that_lacks_what_the_peer_sets_is_updated() {
    let (world, _host) = replicating_to_dublin().await;
    configure(&world).await.unwrap();
    assert!(world.targets.set_calls().is_empty(), "the target leads where the peer is and the peer sets nothing more");

    let mut state = world.site.clone_state();
    let dublin = state.peers.get_mut("west").unwrap();
    dublin.sync_state = admin_types::SYNC_ENABLED;
    dublin.default_bandwidth = admin_types::BucketBandwidth { limit: 2048, is_set: true, ..Default::default() };
    world.site.save_to_disk(state).await.unwrap();
    configure(&world).await.unwrap();
    let set = world.targets.set_calls();
    assert_eq!(set.len(), 1);
    assert_eq!((set[0].1.arn.as_str(), set[0].1.replication_sync, set[0].1.bandwidth_limit, set[0].2), (arn().as_str(), true, 2048, true));
}

#[tokio::test]
async fn a_target_that_cannot_be_updated_or_stored_is_a_failure_of_the_setup() {
    let (world, _host) = replicating_to_dublin().await;
    let mut state = world.site.clone_state();
    state.peers.get_mut("west").unwrap().default_bandwidth = admin_types::BucketBandwidth { limit: 2048, is_set: true, ..Default::default() };
    world.site.save_to_disk(state).await.unwrap();

    world.targets.refuse_set();
    let error = configure(&world).await.unwrap_err();
    assert!(error.to_string().contains("Bucket target update error"), "{error}");

    let (world, _host) = replicating_to_dublin().await;
    let mut state = world.site.clone_state();
    state.peers.get_mut("west").unwrap().default_bandwidth = admin_types::BucketBandwidth { limit: 2048, is_set: true, ..Default::default() };
    world.site.save_to_disk(state).await.unwrap();
    world.meta.refuse("update");
    assert!(configure(&world).await.is_err(), "the new target is not kept in the bucket metadata");
}

#[tokio::test]
async fn a_target_that_cannot_be_created_for_a_peer_is_a_failure_of_the_setup() {
    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, Timestamp::from_secs_nanos(1_700_000_000, 0));
    world.targets.refuse_set();
    let error = configure(&world).await.unwrap_err();
    assert!(error.to_string().contains("Bucket target creation error"), "{error}");
    assert!(world.meta.writes().iter().all(|write| !matches!(write, Write::Update { .. })));
}
