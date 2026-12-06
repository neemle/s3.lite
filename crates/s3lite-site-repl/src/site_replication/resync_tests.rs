//! The resync of the buckets of this site to a peer: it is started for every bucket that replicates to the peer, the buckets
//! that cannot start are listed, and a running resync is cancelled.
use super::world_tests::replication_pool::RecordingReplicationPool;
use super::world_tests::*;
use crate::internal::bucket::replication as sreplication;
use crate::{RESYNC_CANCELED, RESYNC_FAILED, RESYNC_STARTED, admin_types};
use s3lite_time::Timestamp;
use std::sync::Arc;

fn created() -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000, 0)
}

fn repl_of(world: &World) -> &'static crate::ReplState {
    world.site.deps().repl
}

fn dublin() -> admin_types::PeerInfo {
    admin_types::PeerInfo { deployment_id: "west".into(), name: "Dublin".into(), ..Default::default() }
}

fn arn_of(bucket: &str) -> String {
    format!("arn:s3lite:replication::west:{bucket}")
}

/// A group whose peer is replicated to by the buckets in `buckets`, and a pool that records the resyncs it is asked for.
async fn replicating(buckets: &[&str]) -> (World, Arc<RecordingReplicationPool>) {
    let (world, peer) = world_with_peer().await;
    let _ = peer;
    let pool = world.install_resync();
    let endpoint = world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint;
    for bucket in buckets {
        world.objects.add_bucket(bucket, created());
        world.targets.hold(bucket, admin_types::BucketTarget { source_bucket: (*bucket).into(), target_bucket: (*bucket).into(), endpoint: endpoint.trim_start_matches("http://").into(), type_: admin_types::REPLICATION_SERVICE, arn: arn_of(bucket), deployment_id: "west".into(), ..Default::default() });
    }
    let rule = sreplication::Rule { id: "to-west".into(), destination: sreplication::Destination { bucket: arn_of("any"), arn: arn_of("any"), ..Default::default() }, ..Default::default() };
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::Config(sreplication::Config { rules: vec![rule], ..Default::default() }));
    (world, pool)
}

async fn start(world: &World) -> crate::prelude::Result<admin_types::SRResyncOpStatus> {
    world.site.start_resync(repl_of(world), &world.layer, dublin()).await
}

async fn cancel(world: &World) -> crate::prelude::Result<admin_types::SRResyncOpStatus> {
    world.site.cancel_resync(repl_of(world), &world.layer, dublin()).await
}

#[tokio::test]
async fn a_resync_is_started_for_every_bucket_that_replicates_to_the_peer() {
    let (world, pool) = replicating(&["photos", "logs"]).await;
    let status = start(&world).await.unwrap();
    assert_eq!((status.status.as_str(), status.op_type.as_str()), (RESYNC_STARTED.string().as_str(), "start"));
    assert!(status.buckets.is_empty() && status.err_detail.is_empty(), "{status:?}");

    let mut started = pool.started.lock().clone();
    started.sort();
    assert_eq!(started, vec![("logs".to_string(), arn_of("logs"), status.resync_id.clone()), ("photos".to_string(), arn_of("photos"), status.resync_id.clone())]);
    let targets = world.targets.set_calls();
    assert_eq!(targets.len(), 2);
    assert!(targets.iter().all(|(_, target, _)| target.reset_id == status.resync_id && !target.reset_before_date.is_zero()), "the targets are marked with the new resync id");
    assert_eq!(repl_of(&world).site_resync_metrics.status("west").unwrap().resync_id, status.resync_id);

    let error = start(&world).await.unwrap_err();
    assert_eq!(error.to_string(), crate::site_replication::constants::ERR_SR_RESYNC_STARTED.to_string(), "a running resync is not started again");
}

#[tokio::test]
async fn a_resync_names_a_peer_of_the_setup_that_is_not_this_site() {
    let (world, _pool) = replicating(&["photos"]).await;
    let error = world.site.start_resync(repl_of(&world), &world.layer, admin_types::PeerInfo { deployment_id: LOCAL_ID.into(), ..Default::default() }).await.unwrap_err();
    assert_eq!(error.to_string(), crate::site_replication::constants::ERR_SR_RESYNC_TO_SELF.to_string());
    let error = world.site.start_resync(repl_of(&world), &world.layer, admin_types::PeerInfo { deployment_id: "nowhere".into(), ..Default::default() }).await.unwrap_err();
    assert_eq!(error.to_string(), crate::ERR_SR_PEER_NOT_FOUND.to_string());
    let error = world.site.cancel_resync(repl_of(&world), &world.layer, admin_types::PeerInfo { deployment_id: "nowhere".into(), ..Default::default() }).await.unwrap_err();
    assert_eq!(error.to_string(), crate::ERR_SR_PEER_NOT_FOUND.to_string());
}

#[tokio::test]
async fn the_buckets_that_cannot_be_resynced_are_listed_and_a_resync_of_none_fails() {
    // one bucket resyncs, the other one has no target for the peer
    let (world, pool) = replicating(&["photos"]).await;
    world.objects.add_bucket("untargeted", created());
    let status = start(&world).await.unwrap();
    assert_eq!(status.err_detail, "partial failure in starting site resync");
    assert_eq!(status.buckets.len(), 1);
    assert_eq!(status.buckets[0].bucket, "untargeted");
    assert!(status.buckets[0].err_detail.contains("no valid remote target found for this peer Dublin (west)"), "{:?}", status.buckets[0]);
    assert_eq!(pool.started.lock().len(), 1);

    // no bucket resyncs: the whole start fails and the resync is recorded as failed
    let (world, _pool) = replicating(&["photos"]).await;
    *world.meta.replication.lock().unwrap() = Some(ReplicationAnswer::NotConfigured);
    let error = start(&world).await.unwrap_err();
    assert!(error.to_string().contains("all buckets resync failed"), "{error}");
    assert_eq!(repl_of(&world).site_resync_metrics.status("west").unwrap().status, RESYNC_FAILED);
}

#[tokio::test]
async fn a_bucket_whose_target_or_resync_cannot_be_stored_is_listed_with_the_reason() {
    let (world, _pool) = replicating(&["photos", "logs"]).await;
    world.targets.refuse_set();
    let error = start(&world).await.unwrap_err();
    assert!(error.to_string().contains("all buckets resync failed"), "{error}");

    let (world, pool) = replicating(&["photos", "logs"]).await;
    pool.refuse("logs");
    let status = start(&world).await.unwrap();
    assert_eq!(status.buckets.len(), 1);
    assert_eq!((status.buckets[0].bucket.as_str(), status.buckets[0].err_detail.as_str()), ("logs", "the resync of logs is refused"));
    assert_eq!(pool.started.lock().len(), 1);
}

#[tokio::test]
async fn a_site_without_buckets_starts_an_empty_resync() {
    let (world, pool) = replicating(&[]).await;
    let status = start(&world).await.unwrap();
    assert!(status.buckets.is_empty() && pool.started.lock().is_empty());
}

#[tokio::test]
async fn a_running_resync_is_cancelled_and_the_targets_are_released() {
    let (world, pool) = replicating(&["photos"]).await;
    let started = start(&world).await.unwrap();
    let status = cancel(&world).await.unwrap();
    assert_eq!((status.status.as_str(), status.op_type.as_str(), status.resync_id.as_str()), (RESYNC_CANCELED.string().as_str(), "cancel", started.resync_id.as_str()));
    assert!(status.buckets.is_empty());
    assert_eq!(pool.cancelled.lock().clone(), vec![started.resync_id.clone()]);
    let last = world.targets.set_calls().pop().unwrap().1;
    assert!(last.reset_id.is_empty(), "the target no longer carries the resync id");
    assert_eq!(repl_of(&world).site_resync_metrics.status("west").unwrap().status, RESYNC_CANCELED);

    let error = cancel(&world).await.unwrap_err();
    assert_eq!(error.to_string(), crate::site_replication::constants::ERR_SR_RESYNC_CANCELED.to_string(), "a cancelled resync is not cancelled twice");
}

#[tokio::test]
async fn there_is_nothing_to_cancel_where_no_resync_was_started() {
    let (world, pool) = replicating(&["photos"]).await;
    let error = cancel(&world).await.unwrap_err();
    assert_eq!(error.to_string(), crate::ERR_SR_NO_RESYNC.to_string());
    assert!(pool.cancelled.lock().is_empty());
}

#[tokio::test]
async fn a_cancel_that_cannot_release_a_target_or_save_the_status_says_so() {
    let (world, pool) = replicating(&["photos"]).await;
    let started = start(&world).await.unwrap();
    world.targets.refuse_set();
    let status = cancel(&world).await.unwrap();
    assert_eq!(status.buckets.len(), 1);
    assert_eq!(status.buckets[0].bucket, "photos");
    assert!(status.buckets[0].err_detail.contains("refused"), "{:?}", status.buckets[0]);
    assert_eq!(pool.cancelled.lock().clone(), vec![started.resync_id], "the resync is stopped although the target is not released");

    let (world, _pool) = replicating(&["photos"]).await;
    start(&world).await.unwrap();
    world.objects.fail("put");
    assert!(cancel(&world).await.is_err(), "the cancelled status is stored with the drives");
}

#[tokio::test]
async fn a_cancel_leaves_the_buckets_that_already_ended_as_they_are() {
    let (world, _pool) = replicating(&["photos", "logs"]).await;
    start(&world).await.unwrap();
    let metrics = &repl_of(&world).site_resync_metrics;
    let mut running = metrics.status("west").unwrap();
    running.bucket_statuses.insert("logs".into(), crate::RESYNC_COMPLETED);
    running.bucket_statuses.insert("photos".into(), RESYNC_STARTED);
    metrics.update_state(&running).unwrap();
    cancel(&world).await.unwrap();
    let statuses = metrics.status("west").unwrap().bucket_statuses;
    assert_eq!(statuses.get("logs"), Some(&crate::RESYNC_COMPLETED), "{statuses:?}");
    assert_eq!(statuses.get("photos"), Some(&RESYNC_CANCELED), "{statuses:?}");
}
