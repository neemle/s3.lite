//! The healing of one bucket across the sites: the site that changed the bucket last makes a missing bucket at the others,
//! deletes it where it is still held, or purges what is left of a deletion; the failures say which step failed.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use super::{SrBucketMetaInfo, SrBucketStatsSummary, SrStatusInfo};
use crate::{RemoteTargetHealth as _, admin_types};
use s3lite_time::Timestamp;
use std::collections::HashMap;

const BUCKET: &str = "photos";

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(secs, 0)
}

/// A bucket as one site reports it: when it was made and when it was deleted (zero for never).
fn reported(deployment_id: &str, created: i64, deleted: i64) -> SrBucketStatsSummary {
    let created_at = if created == 0 { Timestamp::default() } else { at(created) };
    let deleted_at = if deleted == 0 { Timestamp::default() } else { at(deleted) };
    let sr_bucket_info = admin_types::SRBucketInfo { bucket: BUCKET.into(), created_at, deleted_at, ..Default::default() };
    let mut summary = SrBucketStatsSummary { meta: SrBucketMetaInfo { sr_bucket_info, deployment_id: deployment_id.into() }, ..Default::default() };
    // what the status computation derives from the report of the site
    summary.has_bucket = created != 0;
    summary.bucket_marked_deleted = deleted != 0 && (created == 0 || deleted > created);
    summary
}

/// The status of the bucket across London (this site) and Dublin (`west`).
fn status_of(local: SrBucketStatsSummary, west: SrBucketStatsSummary) -> SrStatusInfo {
    let site = |name: &str, id: &str| (id.to_string(), admin_types::PeerInfo { name: name.into(), deployment_id: id.into(), ..Default::default() });
    SrStatusInfo {
        enabled: true,
        sites: HashMap::from([site("London", LOCAL_ID), site("Dublin", "west")]),
        bucket_stats: HashMap::from([(BUCKET.to_string(), HashMap::from([(LOCAL_ID.to_string(), local), ("west".to_string(), west)]))]),
        ..Default::default()
    }
}

fn operations(peer: &PeerState) -> Vec<String> {
    peer.calls().into_iter().filter_map(|call| if let Call::Bucket(request) = call { Some(format!("{}:{}", request.operation, request.bucket)) } else { None }).collect()
}

async fn heal(world: &World, info: &SrStatusInfo) -> crate::prelude::Result<()> {
    world.site.heal_bucket(&world.layer, BUCKET, info).await
}

#[tokio::test]
async fn a_site_that_is_not_in_a_setup_or_did_not_change_the_bucket_last_heals_nothing() {
    let world = World::new().await;
    heal(&world, &status_of(reported(LOCAL_ID, 100, 0), reported("west", 0, 0))).await.unwrap();

    let (world, peer) = world_with_peer().await;
    heal(&world, &status_of(reported(LOCAL_ID, 100, 0), reported("west", 200, 0))).await.unwrap();
    assert!(operations(&peer).is_empty(), "the other site changed the bucket last: it heals this one");
    heal(&world, &SrStatusInfo::default()).await.unwrap();
    assert!(operations(&peer).is_empty(), "a status that does not know the bucket changes nothing");
}

#[tokio::test]
async fn a_bucket_a_peer_lacks_is_made_there_with_versioning_and_its_replication_configured() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, at(100));
    let info = status_of(reported(LOCAL_ID, 100, 0), reported("west", 0, 0));
    heal(&world, &info).await.unwrap();
    assert_eq!(operations(&peer), vec![format!("make-with-versioning:{BUCKET}"), format!("configure-replication:{BUCKET}")]);
    let Some(Call::Bucket(made)) = peer.calls().into_iter().next() else { panic!("the peer was asked to make the bucket") };
    assert!(made.versioning_enabled && !made.lock_enabled);
    assert!(made.created_at.is_some(), "the peer makes the bucket with the creation time of the latest site");
}

#[tokio::test]
async fn a_peer_that_cannot_make_the_bucket_is_named_in_the_failure() {
    let (world, peer) = world_with_peer().await;
    let info = status_of(reported(LOCAL_ID, 100, 0), reported("west", 0, 0));
    peer.refuse("bucket");
    let error = heal(&world, &info).await.unwrap_err();
    assert!(error.to_string().contains("London->Dublin") && error.to_string().contains("bucket refused by the peer"), "{error}");
    assert_eq!(operations(&peer), vec![format!("make-with-versioning:{BUCKET}")], "the configuration is not sent after a failed make");

    let (world, peer) = world_with_peer().await;
    world.targets.mark_offline(&peer_url(&world));
    let error = heal(&world, &info).await.unwrap_err();
    assert!(error.to_string().contains("unable to use site client for west"), "{error}");
    assert!(operations(&peer).is_empty());
}

fn peer_url(world: &World) -> url::Url {
    url::Url::parse(&world.site.cluster_info().sites.into_iter().find(|site| site.deployment_id == "west").unwrap().endpoint).unwrap()
}

#[tokio::test]
async fn what_the_status_says_of_a_delete_removes_no_bucket_at_the_peers_or_here() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, at(100));
    let info = status_of(reported(LOCAL_ID, 100, 300), reported("west", 200, 0));
    heal(&world, &info).await.unwrap();
    assert!(operations(&peer).is_empty(), "no delete is inferred from the timestamps of the status");
    assert!(world.layer.list_buckets(&crate::GLOBAL_CONTEXT, crate::BucketOptions::default()).await.unwrap().iter().any(|bucket| bucket.name == BUCKET), "the bucket of this site is kept");

    // a site that has no bucket and no record of a delete of its own tells nobody to delete
    heal(&world, &status_of(reported(LOCAL_ID, 0, 300), reported("west", 200, 0))).await.unwrap();
    assert!(operations(&peer).is_empty());

    // a delete this site committed is told again, with the identity of the bucket
    world.owe_bucket_delete(BUCKET).await;
    heal(&world, &status_of(reported(LOCAL_ID, 0, 300), reported("west", 200, 0))).await.unwrap();
    assert_eq!(operations(&peer), vec![format!("silo-delete-bucket:{BUCKET}")]);

    // every site holds the bucket marked as deleted: there is nothing left to do
    let (world, peer) = world_with_peer().await;
    heal(&world, &status_of(reported(LOCAL_ID, 100, 300), reported("west", 100, 300))).await.unwrap();
    assert!(operations(&peer).is_empty());
}

#[tokio::test]
async fn a_delete_a_peer_refused_or_could_not_be_reached_is_reported() {
    let (world, peer) = world_with_peer().await;
    let info = status_of(reported(LOCAL_ID, 0, 300), reported("west", 200, 0));
    world.owe_bucket_delete(BUCKET).await;
    peer.refuse("bucket");
    let error = heal(&world, &info).await.unwrap_err();
    assert!(error.to_string().contains("bucket refused by the peer"), "{error}");

    let (world, peer) = world_with_peer().await;
    world.owe_bucket_delete(BUCKET).await;
    world.targets.mark_offline(&peer_url(&world));
    assert!(heal(&world, &info).await.is_err(), "a peer that cannot be dialed fails the delete");
    assert!(operations(&peer).is_empty());
}

#[tokio::test]
async fn what_is_left_of_a_deleted_bucket_stays_until_every_peer_heard_of_the_delete() {
    let (world, peer) = world_with_peer().await;
    let pools = world.install_pools();
    let info = status_of(reported(LOCAL_ID, 0, 400), reported("west", 0, 300));
    world.owe_bucket_delete(BUCKET).await;
    peer.refuse("bucket");
    assert!(heal(&world, &info).await.is_err(), "the refusal is reported");
    assert_eq!(operations(&peer), vec![format!("silo-delete-bucket:{BUCKET}")], "no purge follows a delete the peer refused");
    assert!(pools.deleted_on_peers.lock().is_empty(), "the marker of the deleted bucket stays, so the delete can be told again");

    let (world, peer) = world_with_peer().await;
    world.owe_bucket_delete(BUCKET).await;
    heal(&world, &info).await.unwrap();
    assert_eq!(operations(&peer), vec![format!("silo-delete-bucket:{BUCKET}"), format!("purge-deleted-bucket:{BUCKET}")], "once the peer heard of it the healing goes on to the purge");
}

#[tokio::test]
async fn what_is_left_of_a_deleted_bucket_is_purged_once_no_site_has_it() {
    let (world, peer) = world_with_peer().await;
    let pools = world.install_pools();
    let info = status_of(reported(LOCAL_ID, 0, 400), reported("west", 0, 300));
    heal(&world, &info).await.unwrap();
    assert_eq!(operations(&peer), vec![format!("purge-deleted-bucket:{BUCKET}")]);
    let deleted = pools.deleted_on_peers.lock().clone();
    assert_eq!(deleted.len(), 1);
    assert!(deleted[0].ends_with(&format!("{BUCKET}")) && deleted[0].contains("deleted"), "the path of the deleted bucket is removed on the peers of the cluster: {deleted:?}");

    peer.refuse("bucket");
    let error = heal(&world, &info).await.unwrap_err();
    assert!(error.to_string().contains("London->Dublin") && error.to_string().contains("bucket refused by the peer"), "{error}");

    // without the pool layer there is no path to purge on the peers of this site
    let (world, peer) = world_with_peer().await;
    heal(&world, &info).await.unwrap();
    assert_eq!(operations(&peer), vec![format!("purge-deleted-bucket:{BUCKET}")]);

    let (world, peer) = world_with_peer().await;
    world.targets.mark_offline(&peer_url(&world));
    let error = heal(&world, &info).await.unwrap_err();
    assert!(error.to_string().contains("unable to use site client for west"), "{error}");
    assert!(operations(&peer).is_empty());
}
