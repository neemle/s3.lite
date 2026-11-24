//! The lock table of a node: write locks are exclusive, read locks share, a lock is released by the request that took it, a refresh
//! keeps the lock of its request alive, a forced unlock frees by resource or by request, and what is not refreshed expires.
use crate::local_locker::LocalLocker;
use s3lite_dsync::LockArgs;
use s3lite_host_ports::HostBed;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn locker() -> LocalLocker {
    let bed: &'static HostBed = Box::leak(Box::new(HostBed::new()));
    LocalLocker::new(bed.ports(), Box::new(|| "node-1".to_string()))
}

fn args(uid: &str, resources: &[&str]) -> LockArgs {
    LockArgs { uid: uid.to_string(), resources: resources.iter().map(|resource| resource.to_string()).collect(), owner: "owner".to_string(), source: String::new(), quorum: None }
}

fn token() -> CancellationToken {
    CancellationToken::new()
}

#[tokio::test]
async fn a_write_lock_is_exclusive_until_the_request_that_took_it_releases_it() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", &["bucket/key"])).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("b", &["bucket/key"])).await.unwrap(), "held by another request");
    assert!(!locker.r_lock(token(), args("c", &["bucket/key"])).await.unwrap(), "a reader waits for the writer");
    assert!(!locker.unlock_exclusive(token(), args("b", &["bucket/key"])).await.unwrap(), "another request cannot release it");
    assert!(locker.unlock_exclusive(token(), args("a", &["bucket/key"])).await.unwrap());
    assert!(!locker.unlock_exclusive(token(), args("a", &["bucket/key"])).await.unwrap(), "released once");
    assert!(locker.lock_exclusive(token(), args("b", &["bucket/key"])).await.unwrap());
}

#[tokio::test]
async fn several_resources_are_locked_together_or_not_at_all() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", &["one"])).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("b", &["two", "one"])).await.unwrap());
    assert!(locker.lock_exclusive(token(), args("c", &["two"])).await.unwrap(), "the free resource was not taken by the refused request");
    let too_many: Vec<String> = (0..10_000).map(|number| format!("r{number}")).collect();
    let refused = locker.lock_exclusive(token(), LockArgs { resources: too_many.clone(), ..args("d", &[]) }).await.unwrap_err().to_string();
    assert!(refused.contains("more than"), "{refused}");
    assert!(locker.unlock_exclusive(token(), LockArgs { resources: too_many, ..args("d", &[]) }).await.is_err());
}

#[tokio::test]
async fn read_locks_share_a_resource_and_keep_a_writer_out() {
    let locker = locker();
    assert!(locker.r_lock(token(), args("r1", &["k"])).await.unwrap());
    assert!(locker.r_lock(token(), args("r2", &["k"])).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("w", &["k"])).await.unwrap(), "readers keep the writer out");
    assert!(locker.r_unlock(token(), args("r1", &["k"])).await.unwrap());
    assert!(locker.r_unlock(token(), args("r2", &["k"])).await.unwrap());
    assert!(locker.lock_exclusive(token(), args("w", &["k"])).await.unwrap());
    assert!(locker.r_unlock(token(), args("r1", &["k"])).await.is_err(), "a write lock is held: a read lock cannot be released");
    assert!(locker.unlock_exclusive(token(), args("w", &["k"])).await.unwrap());
    assert!(locker.r_unlock(token(), args("r1", &["k"])).await.unwrap(), "nothing held is not an error for a reader");
    assert!(locker.r_lock(token(), args("r1", &["a", "b"])).await.is_err(), "a read lock names one resource");
    assert!(locker.r_unlock(token(), args("r1", &["a", "b"])).await.is_err());
    assert!(locker.r_lock(token(), args("r3", &["k"])).await.unwrap());
    assert!(locker.unlock_exclusive(token(), args("r3", &["k"])).await.is_err(), "a read lock cannot be released as a write lock");
}

#[tokio::test]
async fn a_cancelled_request_gets_no_lock_and_no_forced_unlock_or_refresh() {
    let locker = locker();
    let cancelled = token();
    cancelled.cancel();
    assert!(locker.lock_exclusive(cancelled.clone(), args("a", &["k"])).await.is_err());
    assert!(locker.r_lock(cancelled.clone(), args("a", &["k"])).await.is_err());
    assert!(locker.force_unlock(cancelled.clone(), args("a", &["k"])).await.is_err());
    assert!(locker.refresh(cancelled, args("a", &["k"])).await.is_err());
}

#[tokio::test]
async fn a_forced_unlock_frees_resources_or_the_locks_of_a_request_and_a_refresh_tells_whether_the_lock_is_there() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", &["x"])).await.unwrap());
    assert!(locker.lock_exclusive(token(), args("b", &["y"])).await.unwrap());
    assert!(locker.refresh(token(), args("a", &[])).await.unwrap());
    assert!(!locker.refresh(token(), args("nobody", &[])).await.unwrap());
    assert!(locker.force_unlock(token(), args("", &["x"])).await.unwrap(), "by resource");
    assert!(locker.lock_exclusive(token(), args("c", &["x"])).await.unwrap());
    assert!(locker.force_unlock(token(), args("b", &[])).await.unwrap(), "by request");
    assert!(locker.lock_exclusive(token(), args("d", &["y"])).await.unwrap());
    assert!(!locker.force_unlock(token(), args("unknown", &[])).await.unwrap());
}

#[tokio::test]
async fn the_table_is_counted_and_what_is_not_refreshed_expires() {
    let locker = locker();
    assert!(locker.lock_exclusive(token(), args("a", &["x"])).await.unwrap());
    assert!(locker.r_lock(token(), args("b", &["y"])).await.unwrap());
    assert_eq!(locker.dup_lock_map().len(), 2);
    assert_eq!(locker.stats().total, 2);
    assert!(locker.stats().last_cleanup.is_none());
    locker.expire_old_locks(Duration::from_secs(3600));
    let kept = locker.stats();
    assert_eq!((kept.total, kept.reads, kept.writes), (2, 1, 1), "a young lock stays");
    assert!(kept.last_cleanup.is_some());
    tokio::time::sleep(Duration::from_millis(20)).await;
    locker.expire_old_locks(Duration::from_millis(1));
    assert_eq!(locker.stats().total, 0, "an old lock is dropped");
    assert_eq!((locker.string(), locker.is_online(), locker.is_local()), ("node-1".to_string(), true, true));
    locker.close().unwrap();
}

#[tokio::test]
async fn the_locker_serves_the_net_locker_port_the_same_way() {
    use s3lite_dsync::NetLocker;
    let locker = locker();
    let port: &dyn NetLocker = &locker;
    assert!(port.lock_exclusive(token(), args("a", &["k"])).await.unwrap());
    assert!(port.refresh(token(), args("a", &[])).await.unwrap());
    assert!(port.unlock_exclusive(token(), args("a", &["k"])).await.unwrap());
    assert!(port.r_lock(token(), args("b", &["k"])).await.unwrap());
    assert!(port.r_unlock(token(), args("b", &["k"])).await.unwrap());
    assert!(port.lock_exclusive(token(), args("c", &["k"])).await.unwrap());
    assert!(port.force_unlock(token(), args("c", &[])).await.unwrap());
    assert_eq!((port.string(), port.is_online(), port.is_local()), ("node-1".to_string(), true, true));
    port.close().unwrap();
}

const LISTING_SOURCE: &str = "[metacache-server-pool.go:42:(*erasureServerPools).listingRLock()]";

fn holder(source: &str, writer: bool) -> crate::local_locker::LockRequesterInfo {
    crate::local_locker::LockRequesterInfo { source: source.to_string(), writer, ..Default::default() }
}

#[test]
fn only_a_read_lock_of_the_listing_of_the_pool_is_recognised_by_its_source() {
    use crate::local_locker::{is_listing_read_holder, is_listing_read_lock, is_write_lock};
    assert!(is_listing_read_holder(&holder(LISTING_SOURCE, false)));
    assert!(!is_listing_read_holder(&holder(LISTING_SOURCE, true)), "a writer is no listing reader");
    assert!(!is_listing_read_holder(&holder("", false)), "no source");
    assert!(!is_listing_read_holder(&holder("[other.go:42:(*erasureServerPools).listingRLock()]", false)));
    assert!(!is_listing_read_holder(&holder("[metacache-server-pool.go:042:(*erasureServerPools).listingRLock()]", false)), "a line has no leading zero");
    assert!(!is_listing_read_holder(&holder("[metacache-server-pool.go:4x:(*erasureServerPools).listingRLock()]", false)));
    assert!(is_listing_read_lock(&[holder(LISTING_SOURCE, false), holder(LISTING_SOURCE, false)]));
    assert!(!is_listing_read_lock(&[holder(LISTING_SOURCE, false), holder("elsewhere", false)]));
    assert!(is_write_lock(&[holder("", true)]));
    assert!(!is_write_lock(&[holder("", true), holder("", true)]));
}

#[tokio::test(start_paused = true)]
async fn a_writer_that_waits_for_a_listing_reader_is_refused_when_the_reader_stays_and_a_listing_reader_waits_for_a_writer_alike() {
    let locker = locker();
    let listing = LockArgs { source: LISTING_SOURCE.to_string(), ..args("reader", &["k"]) };
    assert!(locker.r_lock(token(), listing.clone()).await.unwrap());
    assert!(!locker.lock_exclusive(token(), args("writer", &["k"])).await.unwrap(), "the reader is still there after the short wait");
    assert!(locker.r_unlock(token(), listing.clone()).await.unwrap());
    assert!(locker.lock_exclusive(token(), args("writer", &["k"])).await.unwrap());
    assert!(!locker.r_lock(token(), LockArgs { uid: "reader2".to_string(), ..listing }).await.unwrap(), "the writer is still there after the short wait");
}

#[tokio::test(start_paused = true)]
async fn a_request_that_is_cancelled_while_it_waits_for_a_listing_reader_fails() {
    let locker = locker();
    assert!(locker.r_lock(token(), LockArgs { source: LISTING_SOURCE.to_string(), ..args("reader", &["k"]) }).await.unwrap());
    let ctx = token();
    let canceller = ctx.clone();
    tokio::spawn(async move { canceller.cancel() });
    assert!(locker.lock_exclusive(ctx, args("writer", &["k"])).await.is_err());
    assert!(locker.wait_queue().queued() == 0, "the waiter gave its place back");
}

fn requester() -> crate::local_locker::LockRequesterInfo {
    crate::local_locker::LockRequesterInfo {
        name: "bucket/key".to_string(),
        writer: true,
        uid: "uid-1".to_string(),
        timestamp: 1_700_000_000_000_000_000,
        time_last_refresh: 1_700_000_001_000_000_000,
        source: LISTING_SOURCE.to_string(),
        group: true,
        owner: "owner-1".to_string(),
        quorum: 3,
    }
}

#[test]
fn the_requester_of_a_lock_crosses_the_wire_whole_and_a_cut_message_is_refused() {
    let info = requester();
    let wire = info.marshal_msg(Vec::new()).unwrap();
    let mut read = crate::local_locker::LockRequesterInfo::default();
    assert!(read.unmarshal_msg(&wire).unwrap().is_empty(), "the whole message is consumed");
    assert_eq!(format!("{read:?}"), format!("{info:?}"));
    for cut in [1, wire.len() / 2, wire.len() - 1] {
        assert!(crate::local_locker::LockRequesterInfo::default().unmarshal_msg(&wire[..cut]).is_err(), "{cut} of {} bytes", wire.len());
    }
}

#[test]
fn the_statistics_of_the_table_cross_the_wire_with_and_without_a_cleanup_time() {
    for last_cleanup in [None, Some(s3lite_time::Timestamp::from_secs_nanos(1_700_000_000, 5))] {
        let stats = crate::local_locker::LockStats { total: 4, writes: 1, reads: 3, lock_queue: 2, locks_abandoned: 7, last_cleanup };
        let wire = stats.marshal_msg(Vec::new()).unwrap();
        let mut read = crate::local_locker::LockStats::default();
        assert!(read.unmarshal_msg(&wire).unwrap().is_empty());
        assert_eq!((read.total, read.writes, read.reads, read.lock_queue, read.locks_abandoned, read.last_cleanup), (4, 1, 3, 2, 7, last_cleanup));
        assert!(crate::local_locker::LockStats::default().unmarshal_msg(&wire[..wire.len() - 1]).is_err());
    }
}

#[test]
fn the_table_of_locks_crosses_the_wire_whole() {
    use crate::local_locker_msgp::{local_lock_map_marshal_msg, local_lock_map_unmarshal_msg};
    let mut table = crate::local_locker::LocalLockMap::new();
    table.insert("bucket/key".to_string(), vec![requester()]);
    table.insert("other".to_string(), Vec::new());
    let wire = local_lock_map_marshal_msg(&table, Vec::new()).unwrap();
    let mut read = crate::local_locker::LocalLockMap::new();
    assert!(local_lock_map_unmarshal_msg(&mut read, &wire).unwrap().is_empty());
    assert_eq!(read.len(), 2);
    assert_eq!(format!("{:?}", read["bucket/key"]), format!("{:?}", table["bucket/key"]));
    assert!(read["other"].is_empty());
    assert!(local_lock_map_unmarshal_msg(&mut read, &wire[..wire.len() - 1]).is_err());
}
