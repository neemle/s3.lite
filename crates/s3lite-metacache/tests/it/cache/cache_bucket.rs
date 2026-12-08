use crate::common::*;
use s3lite_metacache::cmd::*;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::MetacachePeerRef;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use crate::cache::cache_an::{ago, deleted_for, started};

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
    assert_eq!(bucket_metacache.mu.read().caches.len(), 1, "without an object layer nothing is deleted (the reference returns early)");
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
    // pinned (same in the reference): the list is sorted oldest first and the tail past the limit is examined, so the
    // entries that are removed are the MOST recently handed out ones among those idle for over three minutes, and the
    // oldest are kept.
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

pub(super) async fn peer_state_case(metacache: Metacache, peer: Option<Arc<FakePeer>>) -> (anyhow::Result<bool>, Option<Metacache>) {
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
