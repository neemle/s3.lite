//! A replicated bucket delete: the requests a site refuses, the delete it keeps of a bucket it does not have, the delete
//! it still owes its peers, the failures of each step, and the site group a delete belongs to as the membership changes.
use super::world_tests::{LOCAL_ID, World, peer, world_with_peer};
use crate::prelude::Result;
use crate::{SrBucketDelete, SrState, admin_types};
use s3lite_sitepb::pb;
use s3lite_time::Timestamp;

const BUCKET: &str = "photos";
const SCOPE_FILE: &str = "config/silo/site-replication/scope.json";

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_secs_nanos(1_700_000_000 + seconds, 0)
}

fn time(seconds: i64) -> Option<pb::Time> {
    Some(pb::Time { seconds: at(seconds).unix(), nanos: 0 })
}

fn delete_of(scope: &str, created: i64, deleted: i64) -> pb::BucketOpRequest {
    pb::BucketOpRequest {
        bucket: BUCKET.into(),
        operation: admin_types::SITE_DELETE_BUCKET_BKT_OP.to_string(),
        scope: scope.into(),
        target_created_at: time(created),
        deleted_at: time(deleted),
        ..Default::default()
    }
}

async fn ask(world: &World, request: &pb::BucketOpRequest) -> Result<()> {
    world.site.peer_bucket_op(&world.layer, request).await
}

async fn kept(world: &World) -> Option<SrBucketDelete> {
    let path = SrBucketDelete::path(BUCKET);
    let document = crate::read_config(&crate::GLOBAL_CONTEXT, &world.layer, &path).await.ok()?;
    Some(serde_json::from_slice(&document).unwrap())
}

async fn keep(world: &World, path: &str, document: &[u8]) {
    crate::save_config(&crate::GLOBAL_CONTEXT, &world.layer, path, document).await.unwrap();
}

async fn keep_record(world: &World, scope: &str, retry: bool) {
    let record = SrBucketDelete { scope: scope.into(), target_created_at: at(1), deleted_at: at(2), retry };
    keep(world, &SrBucketDelete::path(BUCKET), &serde_json::to_vec(&record).unwrap()).await;
}

async fn scope_of(world: &World) -> String {
    world.site.bucket_delete_scope().await.unwrap()
}

#[tokio::test]
async fn a_delete_that_does_not_name_one_bucket_of_this_site_group_is_refused() {
    let outside = World::new().await;
    assert!(ask(&outside, &delete_of("any", 1, 2)).await.is_err(), "a site without a setup deletes nothing for a peer");

    let (world, _peer) = world_with_peer().await;
    world.objects.add_bucket(BUCKET, at(1));
    let scope = scope_of(&world).await;
    let forced = pb::BucketOpRequest { force_create: true, ..delete_of(&scope, 1, 2) };
    let unnamed_time = pb::BucketOpRequest { target_created_at: None, ..delete_of(&scope, 1, 2) };
    for request in [forced, unnamed_time, delete_of(&scope, 2, 2), delete_of("another group", 1, 2)] {
        assert!(ask(&world, &request).await.is_err(), "{request:?}");
    }
    assert!(world.objects.buckets.lock().unwrap().contains_key(BUCKET));

    keep(&world, SCOPE_FILE, b"not a scope").await;
    assert!(ask(&world, &delete_of(&scope, 1, 2)).await.is_err(), "a site that cannot name its group deletes nothing");
    assert!(world.objects.buckets.lock().unwrap().contains_key(BUCKET));
}

#[tokio::test]
async fn a_bucket_that_cannot_be_looked_up_is_neither_deleted_nor_remembered() {
    let (world, _peer) = world_with_peer().await;
    let scope = scope_of(&world).await;
    world.objects.fail("get_bucket_info");

    assert!(ask(&world, &delete_of(&scope, 1, 2)).await.is_err());
    assert!(kept(&world).await.is_none());
}

#[tokio::test]
async fn only_a_newer_delete_of_a_newer_bucket_replaces_the_one_kept() {
    let (world, _peer) = world_with_peer().await;
    let scope = scope_of(&world).await;
    ask(&world, &delete_of(&scope, 5, 10)).await.unwrap();

    ask(&world, &delete_of(&scope, 8, 20)).await.unwrap();
    assert_eq!(kept(&world).await.unwrap().deleted_at, at(10), "a bucket made before the kept delete is the one it removed");
    ask(&world, &delete_of(&scope, 11, 10)).await.unwrap_err();
    ask(&world, &delete_of(&scope, 5, 9)).await.unwrap();
    assert_eq!(kept(&world).await.unwrap().deleted_at, at(10));
    ask(&world, &delete_of(&scope, 11, 12)).await.unwrap();
    assert_eq!(kept(&world).await.unwrap().deleted_at, at(12));

    keep_record(&world, "an earlier group", false).await;
    ask(&world, &delete_of(&scope, 1, 2)).await.unwrap();
    assert_eq!(kept(&world).await.unwrap().scope, scope, "a delete of an earlier group does not stand in the way");
}

#[tokio::test]
async fn a_delete_that_cannot_be_kept_is_reported_to_the_peer() {
    let (world, _peer) = world_with_peer().await;
    let scope = scope_of(&world).await;

    keep(&world, &SrBucketDelete::path(BUCKET), b"not a record").await;
    assert!(ask(&world, &delete_of(&scope, 1, 2)).await.is_err(), "a record that cannot be read is not overwritten");

    world.objects.files.lock().unwrap().remove(&SrBucketDelete::path(BUCKET));
    world.objects.fail("put");
    assert!(ask(&world, &delete_of(&scope, 1, 2)).await.is_err());
    assert!(kept(&world).await.is_none());
}

#[tokio::test]
async fn only_a_delete_this_site_still_owes_for_a_bucket_that_is_gone_is_told() {
    let (world, peer) = world_with_peer().await;
    let scope = scope_of(&world).await;
    let told = |peer: &peer::PeerState| peer.calls().len();

    for (record_scope, retry) in [(scope.as_str(), false), ("an earlier group", true)] {
        keep_record(&world, record_scope, retry).await;
        world.site.delete_bucket_hook(BUCKET, false).await.unwrap();
    }
    keep_record(&world, &scope, true).await;
    world.site.delete_bucket_hook(BUCKET, false).await.unwrap();
    world.objects.add_bucket(BUCKET, at(3));
    world.site.delete_bucket_hook(BUCKET, false).await.unwrap();
    assert_eq!(told(&peer), 0, "nothing is told of a bucket that was not deleted here");

    world.objects.fail("get_bucket_info");
    assert!(world.site.delete_bucket_hook(BUCKET, false).await.is_err());
    world.objects.heal("get_bucket_info");
    world.objects.fail_reads(true);
    assert!(world.site.delete_bucket_hook(BUCKET, false).await.is_err(), "a record that cannot be read is reported");
    world.objects.fail_reads(false);
    keep(&world, SCOPE_FILE, b"not a scope").await;
    assert!(world.site.delete_bucket_hook(BUCKET, false).await.is_err(), "a delete is not told without a site group");
    assert_eq!(told(&peer), 0);
}

#[tokio::test]
async fn a_delete_stays_owed_while_it_cannot_be_written_down_as_told() {
    let (world, peer) = world_with_peer().await;
    world.owe_bucket_delete(BUCKET).await;
    world.objects.fail("put");

    assert!(world.site.delete_bucket_hook(BUCKET, false).await.is_err());

    assert_eq!(peer.calls().len(), 1, "the peer heard of it");
    assert!(kept(&world).await.unwrap().retry, "so it is told again");
    world.app.infra.objects.svc_set(None);
    assert!(world.site.delete_bucket_hook(BUCKET, false).await.is_err(), "without an object layer there is no record to read");
    assert!(world.site.bucket_delete_scope().await.is_err());
}

/// The state of `state` with the sites of `ids`, last changed at `updated_at`.
fn regrouped(state: &SrState, ids: &[&str], updated_at: Timestamp) -> SrState {
    let peers = ids.iter().map(|id| ((*id).to_string(), admin_types::PeerInfo { deployment_id: (*id).into(), ..Default::default() })).collect();
    SrState { peers, updated_at, ..state.clone() }
}

#[tokio::test]
async fn a_join_starts_a_site_group_a_removal_derives_one_and_other_changes_keep_it() {
    let world = World::new().await;
    let joined = world.join(&[("Dublin", "west", "https://dublin.example")]).await;
    let first = scope_of(&world).await;
    let save = async |state: SrState| {
        world.site.save_to_disk(state).await.unwrap();
        scope_of(&world).await
    };

    assert_eq!(save(regrouped(&joined, &[LOCAL_ID, "west"], at(1))).await, first, "the same sites keep the group");
    let grown = save(regrouped(&joined, &[LOCAL_ID, "west", "east"], at(2))).await;
    assert_ne!(grown, first, "a join starts a group");
    let swapped = save(regrouped(&joined, &[LOCAL_ID, "west", "north"], at(3))).await;
    assert_ne!(swapped, grown, "other sites are another group");
    let shrunk = save(regrouped(&joined, &[LOCAL_ID, "west"], at(4))).await;
    assert_ne!(shrunk, swapped, "a removal derives a group");
    let untimed = save(regrouped(&joined, &[LOCAL_ID, "west", "east"], Timestamp::default())).await;
    assert_ne!(untimed, shrunk, "a state without a time is compared by its sites");
    let same_time = save(regrouped(&joined, &[LOCAL_ID, "west", "east", "north"], Timestamp::default())).await;
    assert_ne!(same_time, untimed);
}

#[tokio::test]
async fn a_state_without_a_scope_file_has_a_group_and_an_unknown_group_stays_unknown() {
    let (world, _peer) = world_with_peer().await;
    let named = scope_of(&world).await;
    world.objects.files.lock().unwrap().remove(SCOPE_FILE);
    let legacy = scope_of(&world).await;
    assert_ne!(legacy, named, "a state of before the scope file is one group of its own");

    keep(&world, SCOPE_FILE, b"not a scope").await;
    let (state, _) = world.site.state_snapshot();
    world.site.save_to_disk(regrouped(&state, &[LOCAL_ID], at(9))).await.unwrap();
    assert!(world.site.bucket_delete_scope().await.is_err(), "nothing is derived from a group that is not known");
}

#[tokio::test]
async fn a_state_is_not_saved_while_its_site_group_cannot_be_read_or_written() {
    let (world, _peer) = world_with_peer().await;
    let (state, _) = world.site.state_snapshot();
    let changed = regrouped(&state, &[LOCAL_ID], at(9));

    world.objects.fail_after("read", 1);
    assert!(world.site.bucket_delete_scope().await.is_err(), "the scope file cannot be read");
    world.objects.heal("read");
    world.objects.fail_reads(true);
    assert!(world.site.save_to_disk(changed.clone()).await.is_err());
    world.objects.fail_reads(false);
    world.objects.fail("put");
    assert!(world.site.save_to_disk(changed).await.is_err());
    assert_eq!(world.site.state_snapshot().0.peers, state.peers, "the state in use is unchanged");
}

#[tokio::test]
async fn a_state_file_that_is_not_a_state_names_no_site_group() {
    let (world, _peer) = world_with_peer().await;
    keep(&world, "config/site-replication/state.json", b"not a state").await;

    assert!(world.site.bucket_delete_scope().await.is_err());
}

#[tokio::test]
async fn a_state_whose_own_file_cannot_be_written_after_its_site_group_is_not_taken_into_use() {
    let (world, _peer) = world_with_peer().await;
    let (state, _) = world.site.state_snapshot();

    world.objects.fail_after("put", 1);

    assert!(world.site.save_to_disk(regrouped(&state, &[LOCAL_ID], at(9))).await.is_err());
    assert_eq!(world.site.state_snapshot().0.peers, state.peers, "the state in use is unchanged");
}
