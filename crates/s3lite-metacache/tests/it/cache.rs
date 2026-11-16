//! Cache lifecycle: status transitions of one cache entry, retention rules, the per-bucket index (find, update, cleanup,
//! delete), the process manager (buckets, trash) and the remote state check. Disk deletes go through the fake env.
use super::common::*;
use s3lite_metacache::cmd::metacache::metacache;
use s3lite_metacache::cmd::*;
use s3lite_metacache::{MetacachePeer, MetacachePeerRef};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

fn ago(secs: i64) -> s3lite_time::Timestamp {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    s3lite_time::Timestamp::from_secs_nanos(now - secs, 0)
}

fn started(id: &str, bucket: &str) -> metacache {
    env();
    metacache {
        id: id.to_string(),
        bucket: bucket.to_string(),
        status: scanStateStarted,
        started: ago(0),
        lastHandout: ago(0),
        lastUpdate: ago(0),
        dataVersion: metacacheStreamVersion,
        ..Default::default()
    }
}

fn deleted_for(bucket: &str) -> Vec<String> {
    env();
    env().deleted.lock().unwrap().iter().filter(|(_, p)| p.contains(&format!("buckets/{}/", bucket))).map(|(_, p)| p.clone()).collect()
}

#[test]
fn the_scan_constants_keep_their_values() {
    env();
    assert_eq!((scanStateNone, scanStateStarted, scanStateSuccess, scanStateError), (0, 1, 2, 3));
    assert_eq!(metacacheMaxRunningAge, Duration::from_secs(60));
    assert_eq!(metacacheMaxClientWait, Duration::from_secs(180));
    assert_eq!(metacacheBlockSize, 5000);
    assert_eq!(metacacheMaxEntries, 5000);
    assert!(!metacacheSharePrefix);
}

#[test]
fn a_started_cache_that_receives_success_ends() {
    env();
    let mut c = started("i", "b");
    assert!(!c.finished());
    let mut u = started("i", "b");
    u.status = scanStateSuccess;
    c.update(u);
    assert_eq!(c.status, scanStateSuccess);
    assert!(c.finished(), "the end time is set when a running scan succeeds");
}

#[test]
fn an_update_cannot_reopen_a_finished_scan() {
    env();
    let mut c = started("i", "b");
    c.status = scanStateSuccess;
    c.ended = ago(5);
    let mut u = started("i", "b");
    u.status = scanStateStarted;
    c.update(u);
    assert_eq!(c.status, scanStateSuccess, "only a started scan takes over a new status");
}

#[test]
fn the_first_error_is_kept_and_turns_the_scan_into_an_error() {
    env();
    let mut c = started("i", "b");
    let mut u = started("i", "b");
    u.error = "disk gone".to_string();
    c.update(u);
    assert_eq!(c.error, "disk gone");
    assert_eq!(c.status, scanStateError);
    assert!(c.finished(), "an errored scan has ended");

    let mut u2 = started("i", "b");
    u2.error = "second".to_string();
    c.update(u2);
    assert_eq!(c.error, "disk gone", "a later error does not replace the first");
}

#[test]
fn an_error_status_from_the_owner_is_taken_over() {
    env();
    let mut c = started("i", "b");
    let mut u = started("i", "b");
    u.status = scanStateError;
    c.update(u);
    assert_eq!(c.status, scanStateError);
}

#[test]
fn a_client_that_was_not_seen_for_three_minutes_drops_the_scan() {
    env();
    let mut c = started("i", "b");
    c.lastHandout = ago(4 * 60);
    let mut u = started("i", "b");
    u.lastHandout = ago(5 * 60); // not newer than ours: the hand-out time stays
    c.update(u);
    assert_eq!(c.status, scanStateError);
    assert_eq!(c.error, "client not seen");
}

#[test]
fn the_hand_out_time_moves_forward_but_never_past_now() {
    env();
    let mut c = started("i", "b");
    c.lastHandout = ago(100);
    let mut u = started("i", "b");
    u.lastHandout = ago(10);
    u.lastUpdate = ago(10);
    c.update(u);
    assert!(c.lastHandout.is_after(ago(30)), "moved to the newer hand-out (its last update time)");

    let mut c = started("i", "b");
    c.lastHandout = ago(10);
    let mut u = started("i", "b");
    u.lastHandout = ago(100);
    u.lastUpdate = ago(100);
    c.update(u);
    assert!(!c.lastHandout.is_before(ago(30)), "an older hand-out never moves it back");
}

#[test]
fn file_not_found_is_sticky() {
    env();
    let mut c = started("i", "b");
    let mut u = started("i", "b");
    u.fileNotFound = true;
    c.update(u);
    assert!(c.fileNotFound);
    c.update(started("i", "b"));
    assert!(c.fileNotFound);
}

#[test]
fn retention_follows_age_state_and_the_pinned_error_rule() {
    env();
    let keep = |c: &metacache| c.worthKeeping();

    // a running scan that has not reported for over a minute is dropped
    let mut stale = started("i", "b");
    stale.lastUpdate = ago(2 * 60);
    assert!(!keep(&stale));
    // a running scan that reported lately is kept
    assert!(keep(&started("i", "b")));

    // a finished cache is kept for 15 minutes after its last hand-out
    let mut done = started("i", "b");
    done.status = scanStateSuccess;
    done.ended = ago(10);
    done.lastHandout = ago(14 * 60);
    assert!(keep(&done));
    done.lastHandout = ago(16 * 60);
    assert!(!keep(&done));

    // pinned (same in Go): the "remove failed listings after 5 minutes" rule is inverted. A finished failed cache that was
    // updated within five minutes is dropped at once, and one older than five minutes is kept.
    let mut failed = started("i", "b");
    failed.status = scanStateError;
    failed.ended = ago(1);
    failed.lastUpdate = ago(10);
    assert!(!keep(&failed), "a fresh failure is not worth keeping");
    failed.lastUpdate = ago(6 * 60);
    assert!(keep(&failed), "an old failure is kept");
    let mut none = failed.clone();
    none.status = scanStateNone;
    assert!(keep(&none));
}

#[tokio::test]
async fn find_cache_returns_a_status_none_cache_unless_asked_to_create() {
    env();
    let b = newBucketMetacache("fc-a", false, host()).await;
    let mut o = opts("fc-a");
    o.ID = "id1".to_string();
    let c = b.findCache(o.clone());
    assert_eq!((c.id.as_str(), c.status), ("id1", scanStateNone));
    assert!(b.mu.read().caches.is_empty(), "nothing is stored");

    o.Create = true;
    o.BaseDir = "dir/".to_string();
    let created = b.findCache(o.clone());
    assert_eq!(created.status, scanStateStarted);
    assert_eq!(created.root, "dir/");
    {
        let g = b.mu.read();
        assert!(g.caches.contains_key("id1"));
        assert_eq!(g.cachesRoot.get("dir/").map(|v| v.as_slice()), Some(&["id1".to_string()][..]));
        assert!(g.updated, "the index is dirty");
    }

    // an existing id is returned as is, with its hand-out time refreshed
    let before = b.mu.read().caches["id1"].lastHandout;
    o.Create = false;
    let again = b.findCache(o);
    assert_eq!(again.status, scanStateStarted);
    assert!(!again.lastHandout.is_before(before));
    assert_eq!(b.mu.read().cachesRoot["dir/"].len(), 1, "no second root entry");
}

#[tokio::test]
async fn find_cache_for_another_bucket_returns_an_empty_cache() {
    env();
    let b = newBucketMetacache("fc-b", false, host()).await;
    let mut o = opts("other-bucket");
    o.ID = "x".to_string();
    o.Create = true;
    let c = b.findCache(o);
    assert_eq!(c.id, "");
    assert!(b.mu.read().caches.is_empty());
}

#[tokio::test]
async fn update_cache_entry_merges_into_a_known_cache_and_refuses_an_unknown_one() {
    env();
    let b = newBucketMetacache("uc", false, host()).await;
    let mut o = opts("uc");
    o.ID = "i1".to_string();
    o.Create = true;
    b.findCache(o);
    let mut u = started("i1", "uc");
    u.status = scanStateSuccess;
    let merged = b.updateCacheEntry(u).unwrap();
    assert_eq!(merged.status, scanStateSuccess);
    assert_eq!(b.mu.read().caches["i1"].status, scanStateSuccess, "stored");

    let e = b.updateCacheEntry(started("unknown", "uc")).err().expect("unknown cache");
    assert!(format!("{:#}", e).to_lowercase().contains("not found"), "{:#}", e);
}

#[tokio::test]
async fn clone_caches_returns_copies_that_do_not_alias_the_index() {
    env();
    let b = newBucketMetacache("cl", false, host()).await;
    let mut o = opts("cl");
    o.ID = "i".to_string();
    o.Create = true;
    o.BaseDir = "r/".to_string();
    b.findCache(o);
    let (mut caches, mut roots) = b.cloneCaches();
    caches.clear();
    roots.clear();
    assert_eq!(b.mu.read().caches.len(), 1);
    assert_eq!(b.mu.read().cachesRoot.len(), 1);
}

#[tokio::test]
async fn delete_cache_forgets_the_cache_and_deletes_its_blocks() {
    env();
    let b = newBucketMetacache("dc", false, host()).await;
    let mut o = opts("dc");
    o.ID = "gone".to_string();
    o.Create = true;
    o.BaseDir = "r/".to_string();
    b.findCache(o);
    b.deleteCache("gone").await;
    {
        let g = b.mu.read();
        assert!(g.caches.is_empty());
        assert!(g.cachesRoot["r/"].is_empty(), "the root index no longer lists it");
    }
    assert_eq!(deleted_for("dc"), [metacachePrefixForID("dc", "gone")]);

    let n = deleted_for("dc").len();
    b.deleteCache("never-existed").await;
    assert_eq!(deleted_for("dc").len(), n, "an unknown id deletes nothing");
}

#[tokio::test]
async fn delete_all_empties_the_index_and_deletes_the_bucket_cache_prefix() {
    env();
    let b = newBucketMetacache("da", false, host()).await;
    for id in ["a", "b"] {
        let mut o = opts("da");
        o.ID = id.to_string();
        o.Create = true;
        b.findCache(o);
    }
    b.deleteAll().await;
    assert!(b.mu.read().caches.is_empty());
    assert!(b.mu.read().cachesRoot.is_empty());
    assert!(b.mu.read().updated);
    assert_eq!(deleted_for("da"), [metacachePrefixForID("da", "/")]);
}

#[tokio::test]
async fn a_new_bucket_index_with_cleanup_wipes_the_old_blocks() {
    env();
    newBucketMetacache("nb-wipe", true, host()).await;
    assert_eq!(deleted_for("nb-wipe"), [metacachePrefixForID("nb-wipe", "/")]);
    newBucketMetacache("nb-keep", false, host()).await;
    assert!(deleted_for("nb-keep").is_empty());
}

#[tokio::test]
async fn cleanup_removes_caches_that_are_not_worth_keeping_or_do_not_belong() {
    env();
    let b = newBucketMetacache("cu", false, host()).await;
    {
        let mut g = b.mu.write();
        g.caches.insert("fresh".to_string(), started("fresh", "cu"));
        let mut stale = started("stale", "cu");
        stale.lastUpdate = ago(5 * 60);
        g.caches.insert("stale".to_string(), stale);
        g.caches.insert("key".to_string(), started("other-id", "cu"));
        g.caches.insert("foreign".to_string(), started("foreign", "cu-foreign"));
    }
    b.cleanup().await;
    let mut left: Vec<String> = b.mu.read().caches.keys().cloned().collect();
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
    let b = newBucketMetacache("lim", false, host()).await;
    let total = metacacheMaxEntries + 2;
    {
        let mut g = b.mu.write();
        for i in 0..total {
            let id = format!("c{:05}", i);
            let mut c = started(&id, "lim");
            c.lastHandout = ago(10 * 60 - i as i64 / 100); // all idle > 3 min; larger i = more recent
            g.caches.insert(id, c);
        }
    }
    b.cleanup().await;
    let left = b.mu.read().caches.len();
    assert_eq!(left, metacacheMaxEntries as usize);
    assert!(b.mu.read().caches.contains_key("c00000"), "the oldest hand-out is kept");
    assert!(!b.mu.read().caches.contains_key(&format!("c{:05}", total - 1)), "the newest hand-out is removed");
    assert!(!b.mu.read().caches.contains_key(&format!("c{:05}", total - 2)));
}

#[tokio::test]
async fn the_manager_hands_out_one_index_per_bucket_and_wipes_old_blocks_once() {
    env();
    let m = manager().clone();
    let a = m.getBucket(&ctx(), "mg-one").await;
    let a2 = m.getBucket(&ctx(), "mg-one").await;
    assert!(Arc::ptr_eq(&a, &a2));
    assert_eq!(a.bucket, "mg-one");
    assert_eq!(deleted_for("mg-one"), [metacachePrefixForID("mg-one", "/")], "cleanup ran when the index was created, not on the second get");
    let b = m.getBucket(&ctx(), "mg-two").await;
    assert!(!Arc::ptr_eq(&a, &b));
}

#[tokio::test]
async fn the_manager_routes_updates_to_the_bucket_and_refuses_unknown_buckets() {
    env();
    let m = manager().clone();
    let e = m.updateCacheEntry(started("x", "mg-unknown")).await.err().expect("unknown bucket");
    assert!(format!("{:#}", e).to_lowercase().contains("not found"), "{:#}", e);

    let b = m.getBucket(&ctx(), "mg-upd").await;
    let mut o = opts("mg-upd");
    o.ID = "u1".to_string();
    o.Create = true;
    b.findCache(o);
    let mut u = started("u1", "mg-upd");
    u.status = scanStateSuccess;
    assert_eq!(m.updateCacheEntry(u).await.unwrap().status, scanStateSuccess);
}

#[tokio::test]
async fn deleting_a_bucket_cache_trashes_recent_caches_and_deletes_old_ones() {
    env();
    let m = manager().clone();
    let b = m.getBucket(&ctx(), "mg-del").await;
    {
        let mut g = b.mu.write();
        g.caches.insert("recent".to_string(), started("recent", "mg-del"));
        let mut old = started("old", "mg-del");
        old.lastUpdate = ago(5 * 60);
        g.caches.insert("old".to_string(), old);
    }
    m.deleteBucketCache("mg-del").await;

    // the bucket is gone from the manager, the recent cache answers from the trash with the bucket-deleted error
    let trashed = m.updateCacheEntry(started("recent", "mg-del")).await.unwrap();
    assert_eq!(trashed.status, scanStateError);
    assert_eq!(trashed.error, "Bucket deleted");
    assert!(m.updateCacheEntry(started("old", "mg-del")).await.is_err(), "the old cache was deleted, not trashed");
    assert!(deleted_for("mg-del").contains(&metacachePrefixForID("mg-del", "old")));
    assert!(!deleted_for("mg-del").contains(&metacachePrefixForID("mg-del", "recent")));

    // deleting a bucket that has no index is a no-op
    m.deleteBucketCache("mg-never").await;
}

async fn peer_state_case(c: metacache, peer: Option<Arc<FakePeer>>) -> (anyhow::Result<()>, Option<metacache>) {
    env();
    let mut o = opts(&c.bucket);
    o.ID = c.id.clone();
    let rpc: MetacachePeerRef = match peer.clone() {
        Some(p) => p,
        None => manager().local_peer(),
    };
    if let Some(p) = &peer {
        *p.answer.lock().unwrap() = Some(c.clone());
    }
    let r = o.checkMetacacheState(&ctx(), &rpc).await;
    let sent = peer.and_then(|p| p.updates.lock().unwrap().last().cloned());
    (r, sent)
}

#[tokio::test]
async fn the_state_check_of_a_remote_cache_follows_its_status() {
    env();
    // never started or file not found
    let mut none = started("s1", "st");
    none.status = scanStateNone;
    let (r, sent) = peer_state_case(none, Some(Arc::new(FakePeer::default()))).await;
    assert!(r.unwrap_err().to_string().to_lowercase().contains("not found"));
    assert!(sent.is_none());
    let mut nf = started("s2", "st");
    nf.fileNotFound = true;
    assert!(peer_state_case(nf, Some(Arc::new(FakePeer::default()))).await.0.is_err());

    // running and reported lately: fine
    let (r, sent) = peer_state_case(started("s3", "st"), Some(Arc::new(FakePeer::default()))).await;
    assert!(r.is_ok() && sent.is_none());

    // running but silent for over a minute: the check fails and marks the cache as failed on its owner
    let mut stale = started("s4", "st");
    stale.lastUpdate = ago(2 * 60);
    let (r, sent) = peer_state_case(stale, Some(Arc::new(FakePeer::default()))).await;
    let err = r.unwrap_err().to_string();
    assert!(err.contains("timeout: list s4 not updated"), "{}", err);
    let sent = sent.expect("the failure is reported to the owner");
    assert_eq!((sent.status, sent.error.as_str()), (scanStateError, "timeout: list s4 not updated"));

    // a failed listing with a message
    let mut failed = started("s5", "st");
    failed.status = scanStateError;
    failed.error = "boom".to_string();
    let (r, _) = peer_state_case(failed, Some(Arc::new(FakePeer::default()))).await;
    assert_eq!(r.unwrap_err().to_string(), "async cache listing failed with: boom");

    // an error status without a message is not a failure of this check
    let mut quiet = started("s6", "st");
    quiet.status = scanStateError;
    assert!(peer_state_case(quiet, Some(Arc::new(FakePeer::default()))).await.0.is_ok());
}

#[tokio::test]
async fn the_state_check_passes_a_peer_failure_through_and_asks_for_the_cache_by_id() {
    env();
    let p = Arc::new(FakePeer::default());
    p.fail.store(true, Ordering::SeqCst);
    let (r, _) = peer_state_case(started("pf", "st2"), Some(p)).await;
    assert!(r.unwrap_err().to_string().contains("peer down"));

    let p = Arc::new(FakePeer::default());
    let (r, _) = peer_state_case(started("pg", "st2"), Some(p.clone())).await;
    r.unwrap();
    assert_eq!(*p.gets.lock().unwrap(), ["pg"]);
}

#[tokio::test]
async fn the_state_check_of_a_local_cache_reads_and_updates_the_local_manager() {
    env();
    let m = manager().clone();
    let b = m.getBucket(&ctx(), "st-local").await;
    let mut o = opts("st-local");
    o.ID = "l1".to_string();
    o.Create = true;
    b.findCache(o.clone());
    let none: MetacachePeerRef = manager().local_peer();
    o.checkMetacacheState(&ctx(), &none).await.expect("a running cache is fine");

    // unknown id: the lookup answers a status-none cache
    let mut unknown = opts("st-local");
    unknown.ID = "nope".to_string();
    assert!(unknown.checkMetacacheState(&ctx(), &none).await.is_err());

    // silent for over a minute: error, and the local cache is marked failed
    b.mu.write().caches.get_mut("l1").unwrap().lastUpdate = ago(2 * 60);
    let e = o.checkMetacacheState(&ctx(), &none).await.unwrap_err();
    assert!(e.to_string().contains("timeout: list l1 not updated"));
    let c = b.mu.read().caches["l1"].clone();
    assert_eq!((c.status, c.error.as_str()), (scanStateError, "timeout: list l1 not updated"));
}

#[tokio::test]
async fn updating_the_listing_goes_to_the_peer_or_the_local_manager() {
    env();
    let m = manager().clone();
    let b = m.getBucket(&ctx(), "ul").await;
    let mut o = opts("ul");
    o.ID = "u1".to_string();
    o.Create = true;
    b.findCache(o.clone());

    let none: MetacachePeerRef = manager().local_peer();
    let mut done = started("u1", "ul");
    done.status = scanStateSuccess;
    assert_eq!(o.updateMetacacheListing(done.clone(), &none).await.unwrap().status, scanStateSuccess);

    let p = Arc::new(FakePeer::default());
    let rpc: MetacachePeerRef = p.clone();
    o.updateMetacacheListing(done, &rpc).await.unwrap();
    assert_eq!(p.updates.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn keep_alive_refreshes_the_hand_out_every_period_until_the_owner_stops_the_scan() {
    env();
    let p = Arc::new(FakePeer::default());
    let rpc: MetacachePeerRef = p.clone();
    let cx = ctx().child();
    let c = started("k1", "ka");
    let cx2 = cx.clone();
    let task = tokio::spawn(async move { c.keepAlive(&cx2, rpc, host()).await });

    // the period is a tenth of the client wait: 18 s
    tokio::time::sleep(Duration::from_secs(17)).await;
    assert_eq!(p.updates.lock().unwrap().len(), 0, "nothing before the first period");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(p.updates.lock().unwrap().len(), 1);
    tokio::time::sleep(Duration::from_secs(18)).await;
    assert_eq!(p.updates.lock().unwrap().len(), 2);

    // the owner reports the scan as finished: the loop ends by itself
    let mut done = started("k1", "ka");
    done.status = scanStateSuccess;
    *p.answer.lock().unwrap() = Some(done);
    tokio::time::sleep(Duration::from_secs(18)).await;
    task.await.expect("keepAlive returned after the scan ended");
    assert_eq!(p.updates.lock().unwrap().len(), 3);
}

#[tokio::test(start_paused = true)]
async fn keep_alive_stops_when_the_request_is_done_and_survives_peer_errors() {
    env();
    let p = Arc::new(FakePeer::default());
    p.fail.store(true, Ordering::SeqCst);
    let rpc: MetacachePeerRef = p.clone();
    let cx = ctx().child();
    let cx2 = cx.clone();
    let task = tokio::spawn(async move { started("k2", "ka").keepAlive(&cx2, rpc, host()).await });
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(!task.is_finished(), "errors from the owner do not end the loop");
    cx.cancel();
    task.await.expect("a canceled request ends the loop");
}
