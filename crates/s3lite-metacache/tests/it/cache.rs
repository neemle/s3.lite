//! Cache lifecycle: status transitions of one cache entry, retention rules, the per-bucket index (find, update, cleanup,
//! delete), the process manager (buckets, trash) and the remote state check. Disk deletes go through the fake env.
use anyhow::anyhow;
use crate::common::{DebugHost, FakePeer, ctx, env, host, manager, opts};
use s3lite_metacache::cmd::{METACACHE_MAX_ENTRIES, METACACHE_STREAM_VERSION, metacache, new_bucket_metacache};
use s3lite_metacache::cmd::metacache::{
    METACACHE_BLOCK_SIZE, METACACHE_MAX_CLIENT_WAIT, METACACHE_MAX_RUNNING_AGE, SCAN_STATE_ERROR,
    SCAN_STATE_NONE, SCAN_STATE_STARTED, SCAN_STATE_SUCCESS,
};
use s3lite_metacache::cmd::metacache_set::metacache_prefix_for_id;
use s3lite_metacache::host::MetacacheHost;
use s3lite_metacache::peer::MetacachePeer;
use super::common::metacache_manager;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::MetacachePeerRef;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn ago(secs: i64) -> s3lite_time::Timestamp {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    s3lite_time::Timestamp::from_secs_nanos(now - secs, 0)
}

fn started(id: &str, bucket: &str) -> Metacache {
    env();
    Metacache {
        id: id.to_string(),
        bucket: bucket.to_string(),
        status: SCAN_STATE_STARTED,
        started: ago(0),
        last_handout: ago(0),
        last_update: ago(0),
        data_version: METACACHE_STREAM_VERSION,
        ..Default::default()
    }
}

fn deleted_for(bucket: &str) -> Vec<String> {
    env();
    env().deleted.lock().unwrap().iter().filter(|(_, item)| item.contains(&format!("buckets/{bucket}/"))).map(|(_, item)| item.clone()).collect()
}

#[test]
fn the_scan_constants_keep_their_values() {
    env();
    assert_eq!((SCAN_STATE_NONE, SCAN_STATE_STARTED, SCAN_STATE_SUCCESS, SCAN_STATE_ERROR), (0, 1, 2, 3));
    assert_eq!(METACACHE_MAX_RUNNING_AGE, Duration::from_mins(1));
    assert_eq!(METACACHE_MAX_CLIENT_WAIT, Duration::from_secs(180));
    assert_eq!(METACACHE_BLOCK_SIZE, 5000);
    assert_eq!(METACACHE_MAX_ENTRIES, 5000);
}

#[test]
fn a_started_cache_that_receives_success_ends() {
    env();
    let mut metacache = started("i", "b");
    assert!(!metacache.finished());
    let mut other_metacache = started("i", "b");
    other_metacache.status = SCAN_STATE_SUCCESS;
    metacache.update(other_metacache);
    assert_eq!(metacache.status, SCAN_STATE_SUCCESS);
    assert!(metacache.finished(), "the end time is set when a running scan succeeds");
}

#[test]
fn an_update_cannot_reopen_a_finished_scan() {
    env();
    let mut metacache = started("i", "b");
    metacache.status = SCAN_STATE_SUCCESS;
    metacache.ended = ago(5);
    let mut other_metacache = started("i", "b");
    other_metacache.status = SCAN_STATE_STARTED;
    metacache.update(other_metacache);
    assert_eq!(metacache.status, SCAN_STATE_SUCCESS, "only a started scan takes over a new status");
}

#[test]
fn the_first_error_is_kept_and_turns_the_scan_into_an_error() {
    env();
    let mut metacache = started("i", "b");
    let mut other_metacache = started("i", "b");
    other_metacache.error = "disk gone".to_string();
    metacache.update(other_metacache);
    assert_eq!(metacache.error, "disk gone");
    assert_eq!(metacache.status, SCAN_STATE_ERROR);
    assert!(metacache.finished(), "an errored scan has ended");

    let mut u2 = started("i", "b");
    u2.error = "second".to_string();
    metacache.update(u2);
    assert_eq!(metacache.error, "disk gone", "a later error does not replace the first");
}

#[test]
fn an_error_status_from_the_owner_is_taken_over() {
    env();
    let mut metacache = started("i", "b");
    let mut other_metacache = started("i", "b");
    other_metacache.status = SCAN_STATE_ERROR;
    metacache.update(other_metacache);
    assert_eq!(metacache.status, SCAN_STATE_ERROR);
}

#[test]
fn a_client_that_was_not_seen_for_three_minutes_drops_the_scan() {
    env();
    let mut metacache = started("i", "b");
    metacache.last_handout = ago(4 * 60);
    let mut other_metacache = started("i", "b");
    other_metacache.last_handout = ago(5 * 60); // not newer than ours: the hand-out time stays
    metacache.update(other_metacache);
    assert_eq!(metacache.status, SCAN_STATE_ERROR);
    assert_eq!(metacache.error, "client not seen");
}

#[test]
fn the_hand_out_time_moves_forward_but_never_past_now() {
    env();
    let mut metacache = started("i", "b");
    metacache.last_handout = ago(100);
    let mut other_metacache = started("i", "b");
    other_metacache.last_handout = ago(10);
    other_metacache.last_update = ago(10);
    metacache.update(other_metacache);
    assert!(metacache.last_handout.is_after(ago(30)), "moved to the newer hand-out (its last update time)");

    let mut metacache = started("i", "b");
    metacache.last_handout = ago(10);
    let mut other_metacache = started("i", "b");
    other_metacache.last_handout = ago(100);
    other_metacache.last_update = ago(100);
    metacache.update(other_metacache);
    assert!(!metacache.last_handout.is_before(ago(30)), "an older hand-out never moves it back");
}

#[test]
fn file_not_found_is_sticky() {
    env();
    let mut metacache = started("i", "b");
    let mut other_metacache = started("i", "b");
    other_metacache.file_not_found = true;
    metacache.update(other_metacache);
    assert!(metacache.file_not_found);
    metacache.update(started("i", "b"));
    assert!(metacache.file_not_found);
}

#[test]
fn retention_follows_age_state_and_the_pinned_error_rule() {
    env();
    let keep = |metacache: &Metacache| metacache.worth_keeping();

    // a running scan that has not reported for over a minute is dropped
    let mut stale = started("i", "b");
    stale.last_update = ago(2 * 60);
    assert!(!keep(&stale));
    // a running scan that reported lately is kept
    assert!(keep(&started("i", "b")));

    // a finished cache is kept for 15 minutes after its last hand-out
    let mut done = started("i", "b");
    done.status = SCAN_STATE_SUCCESS;
    done.ended = ago(10);
    done.last_handout = ago(14 * 60);
    assert!(keep(&done));
    done.last_handout = ago(16 * 60);
    assert!(!keep(&done));

    // pinned (same in Go): the "remove failed listings after 5 minutes" rule is inverted. A finished failed cache that was
    // updated within five minutes is dropped at once, and one older than five minutes is kept.
    let mut failed = started("i", "b");
    failed.status = SCAN_STATE_ERROR;
    failed.ended = ago(1);
    failed.last_update = ago(10);
    assert!(!keep(&failed), "a fresh failure is not worth keeping");
    failed.last_update = ago(6 * 60);
    assert!(keep(&failed), "an old failure is kept");
    let mut none = failed;
    none.status = SCAN_STATE_NONE;
    assert!(keep(&none));
}

#[tokio::test]
async fn find_cache_returns_a_status_none_cache_unless_asked_to_create() {
    env();
    let bucket_metacache = new_bucket_metacache("fc-a", false, host()).await;
    let mut list_path_options = opts("fc-a");
    list_path_options.id = "id1".to_string();
    let cache = bucket_metacache.find_cache(list_path_options.clone());
    assert_eq!((cache.id.as_str(), cache.status), ("id1", SCAN_STATE_NONE));
    assert!(bucket_metacache.mu.read().caches.is_empty(), "nothing is stored");

    list_path_options.create = true;
    list_path_options.base_dir = "dir/".to_string();
    let created = bucket_metacache.find_cache(list_path_options.clone());
    assert_eq!(created.status, SCAN_STATE_STARTED);
    assert_eq!(created.root, "dir/");
    {
        let value = bucket_metacache.mu.read();
        assert!(value.caches.contains_key("id1"));
        assert_eq!(value.caches_root.get("dir/").map(std::vec::Vec::as_slice), Some(&["id1".to_string()][..]));
        assert!(value.updated, "the index is dirty");
    }

    // an existing id is returned as is, with its hand-out time refreshed
    let before = bucket_metacache.mu.read().caches["id1"].last_handout;
    list_path_options.create = false;
    let again = bucket_metacache.find_cache(list_path_options);
    assert_eq!(again.status, SCAN_STATE_STARTED);
    assert!(!again.last_handout.is_before(before));
    assert_eq!(bucket_metacache.mu.read().caches_root["dir/"].len(), 1, "no second root entry");
}

#[tokio::test]
async fn find_cache_for_another_bucket_returns_an_empty_cache() {
    env();
    let bucket_metacache = new_bucket_metacache("fc-b", false, host()).await;
    let mut list_path_options = opts("other-bucket");
    list_path_options.id = "x".to_string();
    list_path_options.create = true;
    let cache = bucket_metacache.find_cache(list_path_options);
    assert_eq!(cache.id, "");
    assert!(bucket_metacache.mu.read().caches.is_empty());
}

#[tokio::test]
async fn update_cache_entry_merges_into_a_known_cache_and_refuses_an_unknown_one() {
    env();
    let bucket_metacache = new_bucket_metacache("uc", false, host()).await;
    let mut list_path_options = opts("uc");
    list_path_options.id = "i1".to_string();
    list_path_options.create = true;
    bucket_metacache.find_cache(list_path_options);
    let mut metacache = started("i1", "uc");
    metacache.status = SCAN_STATE_SUCCESS;
    let merged = bucket_metacache.update_cache_entry(metacache).unwrap();
    assert_eq!(merged.status, SCAN_STATE_SUCCESS);
    assert_eq!(bucket_metacache.mu.read().caches["i1"].status, SCAN_STATE_SUCCESS, "stored");

    let error = bucket_metacache.update_cache_entry(started("unknown", "uc")).err().expect("unknown cache");
    assert!(format!("{error:#}").to_lowercase().contains("not found"), "{error:#}");
}

#[tokio::test]
async fn clone_caches_returns_copies_that_do_not_alias_the_index() {
    env();
    let bucket_metacache = new_bucket_metacache("cl", false, host()).await;
    let mut list_path_options = opts("cl");
    list_path_options.id = "i".to_string();
    list_path_options.create = true;
    list_path_options.base_dir = "r/".to_string();
    bucket_metacache.find_cache(list_path_options);
    let mut caches = bucket_metacache.clone_caches();
    assert_eq!(caches.len(), 1);
    caches.clear();
    assert_eq!(bucket_metacache.mu.read().caches.len(), 1);
}

#[tokio::test]
async fn delete_cache_forgets_the_cache_and_deletes_its_blocks() {
    env();
    let bucket_metacache = new_bucket_metacache("dc", false, host()).await;
    let mut list_path_options = opts("dc");
    list_path_options.id = "gone".to_string();
    list_path_options.create = true;
    list_path_options.base_dir = "r/".to_string();
    bucket_metacache.find_cache(list_path_options);
    bucket_metacache.delete_cache("gone").await;
    {
        let value = bucket_metacache.mu.read();
        assert!(value.caches.is_empty());
        assert!(value.caches_root["r/"].is_empty(), "the root index no longer lists it");
    }
    assert_eq!(deleted_for("dc"), [metacache_prefix_for_id("dc", "gone")]);

    let n = deleted_for("dc").len();
    bucket_metacache.delete_cache("never-existed").await;
    assert_eq!(deleted_for("dc").len(), n, "an unknown id deletes nothing");
}

#[tokio::test]
async fn delete_all_empties_the_index_and_deletes_the_bucket_cache_prefix() {
    env();
    let bucket_metacache = new_bucket_metacache("da", false, host()).await;
    for id in ["a", "b"] {
        let mut list_path_options = opts("da");
        list_path_options.id = id.to_string();
        list_path_options.create = true;
        bucket_metacache.find_cache(list_path_options);
    }
    bucket_metacache.delete_all().await;
    assert!(bucket_metacache.mu.read().caches.is_empty());
    assert!(bucket_metacache.mu.read().caches_root.is_empty());
    assert!(bucket_metacache.mu.read().updated);
    assert_eq!(deleted_for("da"), [metacache_prefix_for_id("da", "/")]);
}

#[tokio::test]
async fn delete_all_without_an_object_layer_leaves_the_index_alone() {
    let no_layer: Arc<dyn s3lite_metacache::MetacacheHost> = Arc::new(s3lite_metacache::DefaultMetacacheHost);
    let bucket_metacache = new_bucket_metacache("da-nolayer", true, no_layer).await;
    let mut list_path_options = opts("da-nolayer");
    list_path_options.id = "x".to_string();
    list_path_options.create = true;
    bucket_metacache.find_cache(list_path_options);
    bucket_metacache.delete_all().await;
    assert_eq!(bucket_metacache.mu.read().caches.len(), 1, "without an object layer nothing is deleted (Go returns early)");
}

#[tokio::test]
async fn a_new_bucket_index_with_cleanup_wipes_the_old_blocks() {
    env();
    new_bucket_metacache("nb-wipe", true, host()).await;
    assert_eq!(deleted_for("nb-wipe"), [metacache_prefix_for_id("nb-wipe", "/")]);
    new_bucket_metacache("nb-keep", false, host()).await;
    assert!(deleted_for("nb-keep").is_empty());
}

#[tokio::test]
async fn cleanup_removes_caches_that_are_not_worth_keeping_or_do_not_belong() {
    env();
    let bucket_metacache = new_bucket_metacache("cu", false, host()).await;
    {
        let mut value = bucket_metacache.mu.write();
        value.caches.insert("fresh".to_string(), started("fresh", "cu"));
        let mut stale = started("stale", "cu");
        stale.last_update = ago(5 * 60);
        value.caches.insert("stale".to_string(), stale);
        value.caches.insert("key".to_string(), started("other-id", "cu"));
        value.caches.insert("foreign".to_string(), started("foreign", "cu-foreign"));
    }
    bucket_metacache.cleanup().await;
    let mut left: Vec<String> = bucket_metacache.mu.read().caches.keys().cloned().collect();
    left.sort();
    assert_eq!(left, ["fresh"], "stale, id-mismatched and foreign-bucket entries are gone");
    assert_eq!(deleted_for("cu").len(), 2, "stale and id-mismatched caches are deleted from the drives");
    assert_eq!(deleted_for("cu-foreign").len(), 1, "the foreign cache is deleted under its own bucket");
}

#[tokio::test]
async fn cleanup_above_the_entry_limit_drops_the_newest_of_the_idle_caches_pinned() {
    env();
    // pinned (same in Go): the list is sorted oldest first and the tail past the limit is examined, so the entries that are
    // removed are the MOST recently handed out ones among those idle for over three minutes, and the oldest are kept.
    let bucket_metacache = new_bucket_metacache("lim", false, host()).await;
    let total = METACACHE_MAX_ENTRIES + 2;
    {
        let mut value = bucket_metacache.mu.write();
        for i in 0..total {
            let id = format!("c{i:05}");
            let mut metacache = started(&id, "lim");
            metacache.last_handout = ago(10 * 60 - i as i64 / 100); // all idle > 3 min; larger i = more recent
            value.caches.insert(id, metacache);
        }
    }
    bucket_metacache.cleanup().await;
    let left = bucket_metacache.mu.read().caches.len();
    assert_eq!(left, METACACHE_MAX_ENTRIES as usize);
    assert!(bucket_metacache.mu.read().caches.contains_key("c00000"), "the oldest hand-out is kept");
    assert!(!bucket_metacache.mu.read().caches.contains_key(&format!("c{:05}", total - 1)), "the newest hand-out is removed");
    assert!(!bucket_metacache.mu.read().caches.contains_key(&format!("c{:05}", total - 2)));
}

#[tokio::test]
async fn the_manager_hands_out_one_index_per_bucket_and_wipes_old_blocks_once() {
    env();
    let metacache_manager = manager().clone();
    let bucket = metacache_manager.get_bucket(&ctx(), "mg-one").await;
    let a2 = metacache_manager.get_bucket(&ctx(), "mg-one").await;
    assert!(Arc::ptr_eq(&bucket, &a2));
    assert_eq!(bucket.bucket, "mg-one");
    assert_eq!(deleted_for("mg-one"), [metacache_prefix_for_id("mg-one", "/")], "cleanup ran when the index was created, not on the second get");
    let other_bucket = metacache_manager.get_bucket(&ctx(), "mg-two").await;
    assert!(!Arc::ptr_eq(&bucket, &other_bucket));
}

#[tokio::test]
async fn the_manager_routes_updates_to_the_bucket_and_refuses_unknown_buckets() {
    env();
    let metacache_manager = manager().clone();
    let error = metacache_manager.update_cache_entry(started("x", "mg-unknown")).await.err().expect("unknown bucket");
    assert!(format!("{error:#}").to_lowercase().contains("not found"), "{error:#}");

    let bucket = metacache_manager.get_bucket(&ctx(), "mg-upd").await;
    let mut list_path_options = opts("mg-upd");
    list_path_options.id = "u1".to_string();
    list_path_options.create = true;
    bucket.find_cache(list_path_options);
    let mut metacache = started("u1", "mg-upd");
    metacache.status = SCAN_STATE_SUCCESS;
    assert_eq!(metacache_manager.update_cache_entry(metacache).await.unwrap().status, SCAN_STATE_SUCCESS);
}

#[tokio::test]
async fn deleting_a_bucket_cache_trashes_recent_caches_and_deletes_old_ones() {
    env();
    let metacache_manager = manager().clone();
    let bucket = metacache_manager.get_bucket(&ctx(), "mg-del").await;
    {
        let mut value = bucket.mu.write();
        value.caches.insert("recent".to_string(), started("recent", "mg-del"));
        let mut old = started("old", "mg-del");
        old.last_update = ago(5 * 60);
        value.caches.insert("old".to_string(), old);
    }
    metacache_manager.delete_bucket_cache("mg-del").await;

    // the bucket is gone from the manager, the recent cache answers from the trash with the bucket-deleted error
    let trashed = metacache_manager.update_cache_entry(started("recent", "mg-del")).await.unwrap();
    assert_eq!(trashed.status, SCAN_STATE_ERROR);
    assert_eq!(trashed.error, "Bucket deleted");
    assert!(metacache_manager.update_cache_entry(started("old", "mg-del")).await.is_err(), "the old cache was deleted, not trashed");
    assert!(deleted_for("mg-del").contains(&metacache_prefix_for_id("mg-del", "old")));
    assert!(!deleted_for("mg-del").contains(&metacache_prefix_for_id("mg-del", "recent")));

    // deleting a bucket that has no index is a no-op
    metacache_manager.delete_bucket_cache("mg-never").await;
}

async fn peer_state_case(metacache: Metacache, peer: Option<Arc<FakePeer>>) -> (anyhow::Result<bool>, Option<Metacache>) {
    env();
    let mut list_path_options = opts(&metacache.bucket);
    list_path_options.id = metacache.id.clone();
    let rpc: MetacachePeerRef = match peer.clone() {
        Some(part) => part,
        None => manager().local_peer(),
    };
    if let Some(part) = &peer {
        *part.answer.lock().unwrap() = Some(metacache.clone());
    }
    let check_metacache_state = list_path_options.check_metacache_state(&ctx(), &rpc).await;
    let sent = peer.and_then(|part| part.updates.lock().unwrap().last().cloned());
    (check_metacache_state, sent)
}

#[tokio::test]
async fn the_state_check_of_a_remote_cache_follows_its_status() {
    env();
    // never started or file not found
    let mut none = started("s1", "st");
    none.status = SCAN_STATE_NONE;
    let (value, sent) = peer_state_case(none, Some(Arc::new(FakePeer::default()))).await;
    assert!(value.unwrap_err().to_string().to_lowercase().contains("not found"));
    assert!(sent.is_none());
    let mut nf = started("s2", "st");
    nf.file_not_found = true;
    assert!(peer_state_case(nf, Some(Arc::new(FakePeer::default()))).await.0.is_err());

    // running and reported lately: fine
    let (value, sent) = peer_state_case(started("s3", "st"), Some(Arc::new(FakePeer::default()))).await;
    assert!(matches!(value, Ok(false)) && sent.is_none(), "a running cache is not finished");

    // running but silent for over a minute: the check fails and marks the cache as failed on its owner
    let mut stale = started("s4", "st");
    stale.last_update = ago(2 * 60);
    let (value, sent) = peer_state_case(stale, Some(Arc::new(FakePeer::default()))).await;
    let err = value.unwrap_err().to_string();
    assert!(err.contains("timeout: list s4 not updated"), "{}", err);
    let sent = sent.expect("the failure is reported to the owner");
    assert_eq!((sent.status, sent.error.as_str()), (SCAN_STATE_ERROR, "timeout: list s4 not updated"));

    // a failed listing with a message
    let mut failed = started("s5", "st");
    failed.status = SCAN_STATE_ERROR;
    failed.error = "boom".to_string();
    let (value, _) = peer_state_case(failed, Some(Arc::new(FakePeer::default()))).await;
    assert_eq!(value.unwrap_err().to_string(), "async cache listing failed with: boom");

    // an error status without a message is not a failure of this check
    let mut quiet = started("s6", "st");
    quiet.status = SCAN_STATE_ERROR;
    assert!(matches!(peer_state_case(quiet, Some(Arc::new(FakePeer::default()))).await.0, Ok(false)));
}

#[tokio::test]
async fn the_state_check_passes_a_peer_failure_through_and_asks_for_the_cache_by_id() {
    env();
    let part = Arc::new(FakePeer::default());
    part.fail.store(true, Ordering::SeqCst);
    let (value, _) = peer_state_case(started("pf", "st2"), Some(part)).await;
    assert!(value.unwrap_err().to_string().contains("peer down"));

    let part = Arc::new(FakePeer::default());
    let (value, _) = peer_state_case(started("pg", "st2"), Some(part.clone())).await;
    value.unwrap();
    assert_eq!(*part.gets.lock().unwrap(), ["pg"]);
}

#[tokio::test]
async fn the_state_check_of_a_local_cache_reads_and_updates_the_local_manager() {
    env();
    let metacache_manager = manager().clone();
    let bucket = metacache_manager.get_bucket(&ctx(), "st-local").await;
    let mut list_path_options = opts("st-local");
    list_path_options.id = "l1".to_string();
    list_path_options.create = true;
    bucket.find_cache(list_path_options.clone());
    let none: MetacachePeerRef = manager().local_peer();
    assert!(!list_path_options.check_metacache_state(&ctx(), &none).await.expect("a running cache is fine"));

    // unknown id: the lookup answers a status-none cache
    let mut unknown = opts("st-local");
    unknown.id = "nope".to_string();
    assert!(unknown.check_metacache_state(&ctx(), &none).await.is_err());

    // silent for over a minute: error, and the local cache is marked failed
    bucket.mu.write().caches.get_mut("l1").unwrap().last_update = ago(2 * 60);
    let error = list_path_options.check_metacache_state(&ctx(), &none).await.unwrap_err();
    assert!(error.to_string().contains("timeout: list l1 not updated"));
    let value = bucket.mu.read().caches["l1"].clone();
    assert_eq!((value.status, value.error.as_str()), (SCAN_STATE_ERROR, "timeout: list l1 not updated"));
}

#[tokio::test]
async fn updating_the_listing_goes_to_the_peer_or_the_local_manager() {
    env();
    let metacache_manager = manager().clone();
    let bucket = metacache_manager.get_bucket(&ctx(), "ul").await;
    let mut list_path_options = opts("ul");
    list_path_options.id = "u1".to_string();
    list_path_options.create = true;
    bucket.find_cache(list_path_options.clone());

    let none: MetacachePeerRef = manager().local_peer();
    let mut done = started("u1", "ul");
    done.status = SCAN_STATE_SUCCESS;
    assert_eq!(list_path_options.update_metacache_listing(done.clone(), &none).await.unwrap().status, SCAN_STATE_SUCCESS);

    let part = Arc::new(FakePeer::default());
    let rpc: MetacachePeerRef = part.clone();
    list_path_options.update_metacache_listing(done, &rpc).await.unwrap();
    assert_eq!(part.updates.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn keep_alive_refreshes_the_hand_out_every_period_until_the_owner_stops_the_scan() {
    env();
    let part = Arc::new(FakePeer::default());
    let rpc: MetacachePeerRef = part.clone();
    let context = ctx().child();
    let metacache = started("k1", "ka");
    let cx2 = context.clone();
    let task = tokio::spawn(async move { metacache.keep_alive(&cx2, rpc, host()).await });

    // the period is a tenth of the client wait: 18 s
    tokio::time::sleep(Duration::from_secs(17)).await;
    assert_eq!(part.updates.lock().unwrap().len(), 0, "nothing before the first period");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(part.updates.lock().unwrap().len(), 1);
    tokio::time::sleep(Duration::from_secs(18)).await;
    assert_eq!(part.updates.lock().unwrap().len(), 2);

    // the owner reports the scan as finished: the loop ends by itself
    let mut done = started("k1", "ka");
    done.status = SCAN_STATE_SUCCESS;
    *part.answer.lock().unwrap() = Some(done);
    tokio::time::sleep(Duration::from_secs(18)).await;
    task.await.expect("keepAlive returned after the scan ended");
    assert_eq!(part.updates.lock().unwrap().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn keep_alive_stops_when_the_request_is_done_and_survives_peer_errors() {
    env();
    let part = Arc::new(FakePeer::default());
    part.fail.store(true, Ordering::SeqCst);
    let rpc: MetacachePeerRef = part.clone();
    let context = ctx().child();
    let cx2 = context.clone();
    let task = tokio::spawn(async move { started("k2", "ka").keep_alive(&cx2, rpc, host()).await });
    tokio::time::sleep(Duration::from_mins(1)).await;
    assert!(!task.is_finished(), "errors from the owner do not end the loop");
    context.cancel();
    task.await.expect("a canceled request ends the loop");
}

#[test]
fn a_hand_out_time_in_the_future_is_clamped_to_now() {
    env();
    let mut metacache = started("i", "b");
    metacache.last_handout = ago(100);
    let mut other_metacache = started("i", "b");
    other_metacache.last_handout = ago(-1000);
    other_metacache.last_update = ago(-1000);
    metacache.update(other_metacache);
    assert!(!metacache.last_handout.is_after(ago(-5)), "a peer with a wrong clock cannot push the hand-out into the future");
    assert!(metacache.last_handout.is_after(ago(30)));
}

#[tokio::test]
async fn above_the_entry_limit_caches_that_were_handed_out_lately_are_all_kept() {
    env();
    let bucket_metacache = new_bucket_metacache("lim-recent", false, host()).await;
    let total = METACACHE_MAX_ENTRIES + 3;
    {
        let mut value = bucket_metacache.mu.write();
        for i in 0..total {
            let id = format!("r{i:05}");
            value.caches.insert(id.clone(), started(&id, "lim-recent"));
        }
    }
    bucket_metacache.cleanup().await;
    assert_eq!(bucket_metacache.mu.read().caches.len(), total, "nothing is idle for three minutes, so nothing is dropped");
}

#[tokio::test]
async fn the_manager_hands_out_the_host_it_was_built_over() {
    env();
    assert!(manager().host().object_layer_ready(), "the fake host of this binary is ready");
}

#[tokio::test]
async fn the_state_check_accepts_a_finished_cache_that_was_updated_lately() {
    env();
    let mut done = started("s7", "st");
    done.status = SCAN_STATE_SUCCESS;
    done.ended = ago(1);
    let (value, sent) = peer_state_case(done, Some(Arc::new(FakePeer::default()))).await;
    assert!(matches!(value, Ok(true)) && sent.is_none(), "a finished cache says so");
}

#[tokio::test(start_paused = true)]
async fn keep_alive_reports_what_it_does_when_the_host_prints_debug_output() {
    env();
    let debug_host: Arc<dyn s3lite_metacache::MetacacheHost> = Arc::new(DebugHost);
    let period = Duration::from_secs(19);

    // a failing owner, then an owner that still scans, then one that finished the scan
    let part = Arc::new(FakePeer::default());
    part.fail.store(true, Ordering::SeqCst);
    let rpc: MetacachePeerRef = part.clone();
    let context = ctx().child();
    let (cx2, host2) = (context.clone(), debug_host.clone());
    let task = tokio::spawn(async move { started("kd", "ka").keep_alive(&cx2, rpc, host2).await });
    tokio::time::sleep(period).await;
    assert_eq!(part.updates.lock().unwrap().len(), 0, "the failed update is not recorded");
    part.fail.store(false, Ordering::SeqCst);
    tokio::time::sleep(period).await;
    assert_eq!(part.updates.lock().unwrap().len(), 1, "a running scan is refreshed");
    let mut done = started("kd", "ka");
    done.status = SCAN_STATE_SUCCESS;
    *part.answer.lock().unwrap() = Some(done);
    tokio::time::sleep(period).await;
    task.await.expect("the loop ends when the scan is over");
}

#[tokio::test]
async fn the_bucket_index_prints_debug_output_for_new_and_existing_caches() {
    env();
    let bucket_metacache = new_bucket_metacache("dbg", false, Arc::new(DebugHost)).await;
    let mut list_path_options = opts("dbg");
    list_path_options.id = "d1".to_string();
    list_path_options.create = true;
    assert_eq!(bucket_metacache.find_cache(list_path_options.clone()).status, SCAN_STATE_STARTED);
    assert_eq!(bucket_metacache.find_cache(list_path_options).status, SCAN_STATE_STARTED, "the existing cache is returned");
    let mut silent = started("odd", "dbg");
    silent.last_update = ago(5 * 60);
    bucket_metacache.mu.write().caches.insert("odd".to_string(), silent);
    bucket_metacache.cleanup().await;
    assert!(!bucket_metacache.mu.read().caches.contains_key("odd"));
}
