use crate::common::*;
use s3lite_metacache::cmd::*;
use s3lite_metacache::cmd::metacache::Metacache;
use s3lite_metacache::MetacachePeerRef;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

pub(super) fn ago(secs: i64) -> s3lite_time::Timestamp {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    s3lite_time::Timestamp::from_secs_nanos(now - secs, 0)
}

pub(super) fn started(id: &str, bucket: &str) -> Metacache {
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

pub(super) fn deleted_for(bucket: &str) -> Vec<String> {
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
