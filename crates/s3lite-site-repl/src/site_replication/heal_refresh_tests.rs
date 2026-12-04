//! The refresh of a setup: every bucket of this site is healed with the status the peers report, a refresh runs on every tick
//! of the schedule while this site is the leader, and the routine waits for the lease of the leader.
use super::world_tests::peer::{Call, PeerState};
use super::world_tests::*;
use crate::{HealSchedule, LockContext, admin_types};
use s3lite_ctx::Ctx;
use s3lite_service_core::cmd::SharedLock;
use s3lite_time::Timestamp;
use std::sync::Arc;
use std::time::Duration;

const BUCKET: &str = "photos";

fn at(secs: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + secs, 0)
}

fn tags_xml() -> Vec<u8> {
    b"<Tagging><TagSet><Tag><Key>team</Key><Value>blue</Value></Tag></TagSet></Tagging>".to_vec()
}

/// A site that has the bucket `photos`, made at 200 and tagged at 300, grouped with a peer that made the same bucket at 100.
async fn tagged_here_untagged_there() -> (World, Arc<PeerState>) {
    let (world, peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, at(200));
    let mut metadata = crate::new_bucket_metadata(BUCKET);
    metadata.created = at(200);
    metadata.tagging_config_xml = tags_xml();
    metadata.tagging_config_updated_at = at(300);
    world.meta.store(metadata);
    peer.meta_info.lock().buckets.insert(BUCKET.into(), admin_types::SRBucketInfo { bucket: BUCKET.into(), created_at: at(100), ..Default::default() });
    (world, peer)
}

fn tag_items(peer: &PeerState) -> Vec<admin_types::SRBucketMeta> {
    peer.calls().into_iter().filter_map(|call| if let Call::BucketMeta(item) = call { Some(item) } else { None }).filter(|item| item.type_ == admin_types::SR_BUCKET_META_TYPE_TAGS).collect()
}

fn meta_info_calls(peer: &PeerState) -> usize {
    peer.calls().into_iter().filter(|call| matches!(call, Call::MetaInfo)).count()
}

fn bucket_operations(peer: &PeerState) -> Vec<String> {
    peer.calls().into_iter().filter_map(|call| if let Call::Bucket(request) = call { Some(format!("{}:{}", request.operation, request.bucket)) } else { None }).collect()
}

#[tokio::test]
async fn every_bucket_is_healed_with_what_the_peers_report() {
    let (world, peer) = tagged_here_untagged_there().await;
    world.site.heal_buckets(&world.layer).await.unwrap();
    let items = tag_items(&peer);
    assert_eq!(items.len(), 1);
    assert_eq!((items[0].bucket.as_str(), items[0].updated_at), (BUCKET, at(300)));
    assert!(items[0].tags.is_some(), "the peer is sent the tags of this site");
    assert!(bucket_operations(&peer).is_empty(), "both sites have the bucket");
}

#[tokio::test]
async fn the_expiry_rules_are_healed_too_when_the_setup_replicates_them() {
    let (world, peer) = tagged_here_untagged_there().await;
    let mut state = world.site.clone_state();
    state.peers.values_mut().for_each(|peer| peer.replicate_ilm_expiry = true);
    world.site.save_to_disk(state).await.unwrap();
    let mut lifecycle = crate::internal::bucket::lifecycle::Lifecycle::unmarshal_xml_bytes(b"<LifecycleConfiguration><Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix>old/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>").unwrap();
    lifecycle.expiry_updated_at = Some(at(400));
    let mut metadata = world.meta.metadata.lock().unwrap().get(BUCKET).cloned().unwrap();
    metadata.lifecycle_config = Some(Arc::new(lifecycle));
    world.meta.store(metadata);
    world.site.heal_buckets(&world.layer).await.unwrap();
    let rules: Vec<_> = peer.calls().into_iter().filter_map(|call| if let Call::BucketMeta(item) = call { Some(item) } else { None }).filter(|item| item.type_ == admin_types::SR_BUCKET_META_LC_CONFIG).collect();
    assert_eq!(rules.len(), 1, "the peer is sent the expiry rules of this site");
    assert_eq!(rules[0].updated_at, at(400));
}

#[tokio::test]
async fn a_bucket_deleted_everywhere_is_purged_and_a_failing_listing_stops_the_heal() {
    let (world, peer) = world_with_peer().await;
    world.objects.add_deleted_bucket("old", Timestamp::default(), at(400));
    world.site.heal_buckets(&world.layer).await.unwrap();
    assert_eq!(bucket_operations(&peer), vec!["purge-deleted-bucket:old".to_string()]);

    world.objects.fail("list_buckets");
    assert!(world.site.heal_buckets(&world.layer).await.is_err());
}

#[tokio::test]
async fn a_bucket_made_again_after_its_deletion_is_healed_as_a_live_one() {
    let (world, peer) = tagged_here_untagged_there().await;
    // the layer lists the bucket with the time it was deleted before it was made again
    world.objects.add_deleted_bucket(BUCKET, at(200), at(150));
    world.site.heal_buckets(&world.layer).await.unwrap();
    assert_eq!(tag_items(&peer).len(), 1);
}

#[tokio::test]
async fn a_refresh_does_nothing_for_a_site_that_is_in_no_setup_and_heals_for_one_that_is() {
    let world = World::new().await;
    world.site.heal_tick(world.site.deps().repl, &world.layer, &HealSchedule::default()).await;
    assert!(world.meta.writes().is_empty());

    let (world, peer) = tagged_here_untagged_there().await;
    // a refresh that takes longer than the schedule allows is told so
    let schedule = HealSchedule { interval: Duration::from_millis(5), slow_refresh: Duration::ZERO };
    world.site.heal_tick(world.site.deps().repl, &world.layer, &schedule).await;
    assert!(meta_info_calls(&peer) >= 1, "the peers are asked for their status");
    assert_eq!(tag_items(&peer).len(), 1);
}

#[tokio::test]
async fn the_leader_refreshes_on_every_tick_until_its_lease_ends() {
    let (world, peer) = tagged_here_untagged_there().await;
    let lease = Ctx::background().child();
    let schedule = HealSchedule { interval: Duration::from_millis(10), slow_refresh: Duration::from_secs(10) };
    let healing = {
        let (site, layer, lease) = (world.site.clone(), world.layer.clone(), lease.clone());
        let repl = site.deps().repl;
        tokio::spawn(async move { site.heal_with_leadership(repl, &lease, layer, schedule).await })
    };
    let mut waited = 0;
    while meta_info_calls(&peer) < 2 && waited < 500 {
        tokio::time::sleep(Duration::from_millis(10)).await;
        waited += 1;
    }
    assert!(meta_info_calls(&peer) >= 2, "the refresh ran more than once");
    assert!(!healing.is_finished(), "the leader keeps refreshing while it holds the lease");
    lease.cancel();
    tokio::time::timeout(Duration::from_secs(5), healing).await.expect("the heal ends with the lease").unwrap();
}

fn leader_lock(world: &World) -> tokio::sync::mpsc::Sender<LockContext> {
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    let lock = SharedLock { lock_context: sender.clone(), lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)), timeout: s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout(Duration::from_secs(1), Duration::from_secs(1)) };
    world.app.infra.leader_lock.svc_set(Some(Arc::new(lock)));
    sender
}

fn lease_of(ctx: &Ctx) -> LockContext {
    LockContext { ctx: ctx.clone(), cancel: None }
}

#[tokio::test]
async fn the_routine_waits_for_the_lease_of_the_leader_and_ends_with_the_subsystem() {
    // the subsystem ends before any lease is given
    let (world, _peer) = tagged_here_untagged_there().await;
    let sender = leader_lock(&world);
    let ended = tokio_util::sync::CancellationToken::new();
    let routine = {
        let (site, layer, token) = (world.site.clone(), world.layer.clone(), ended.clone());
        let repl = site.deps().repl;
        tokio::spawn(async move { site.start_heal_routine(repl, token, layer).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!routine.is_finished(), "no lease: the routine waits");
    ended.cancel();
    tokio::time::timeout(Duration::from_secs(5), routine).await.expect("the routine ends with the subsystem").unwrap();
    drop(sender);

    // a lease that was already revoked is skipped and a live one is held until it ends
    let (world, _peer) = tagged_here_untagged_there().await;
    let sender = leader_lock(&world);
    let ended = tokio_util::sync::CancellationToken::new();
    let routine = {
        let (site, layer, token) = (world.site.clone(), world.layer.clone(), ended.clone());
        let repl = site.deps().repl;
        tokio::spawn(async move { site.start_heal_routine(repl, token, layer).await })
    };
    let revoked = Ctx::background().child();
    revoked.cancel();
    sender.send(lease_of(&revoked)).await.unwrap();
    let live = Ctx::background().child();
    sender.send(lease_of(&live)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!routine.is_finished(), "the routine heals while the lease lives");
    live.cancel();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!routine.is_finished(), "an ended lease is followed by the wait for the next one: revocations still reach the sites");
    ended.cancel();
    tokio::time::timeout(Duration::from_secs(5), routine).await.expect("the routine ends with the subsystem").unwrap();
}

#[tokio::test]
async fn a_routine_that_is_ended_while_it_holds_the_lease_does_not_wait_for_another() {
    let (world, _peer) = tagged_here_untagged_there().await;
    let sender = leader_lock(&world);
    let ended = tokio_util::sync::CancellationToken::new();
    let routine = {
        let (site, layer, token) = (world.site.clone(), world.layer.clone(), ended.clone());
        let repl = site.deps().repl;
        tokio::spawn(async move { site.start_heal_routine(repl, token, layer).await })
    };
    let live = Ctx::background().child();
    sender.send(lease_of(&live)).await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!routine.is_finished(), "the routine heals while the lease lives");
    ended.cancel();
    tokio::time::timeout(Duration::from_secs(5), routine).await.expect("the routine ends with the subsystem").unwrap();
}

#[tokio::test]
async fn a_routine_whose_leader_lock_can_give_no_more_leases_ends() {
    let (world, _peer) = tagged_here_untagged_there().await;
    // the lock keeps no sender of the channel it is read from: nobody can give a lease any more
    let (kept, _unread) = tokio::sync::mpsc::channel(1);
    let (given, receiver) = tokio::sync::mpsc::channel::<LockContext>(1);
    drop(given);
    let lock = SharedLock { lock_context: kept, lock_context_rx: Arc::new(tokio::sync::Mutex::new(receiver)), timeout: s3lite_kernel::domain::kernel::dynamic_timeouts::new_dynamic_timeout(Duration::from_secs(1), Duration::from_secs(1)) };
    world.app.infra.leader_lock.svc_set(Some(Arc::new(lock)));
    let ended = tokio_util::sync::CancellationToken::new();
    let repl = world.site.deps().repl;
    tokio::time::timeout(Duration::from_secs(5), world.site.clone().start_heal_routine(repl, ended.clone(), world.layer.clone())).await.expect("with no lease to wait for the routine ends");
    assert!(!ended.is_cancelled(), "the subsystem itself was not ended");
}
