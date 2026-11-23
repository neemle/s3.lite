//! The node-local lock table: grants, refusals, unlocks, refresh, forced unlocks, expiry, the bounded wait for a
//! listing recovery and the queue limit.
use s3lite_crypto::internal::crypto::Type;
use s3lite_erasure::cmd::ReadAt;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{
    AppState, BucketMetadataRegistry, LocalLockMap, LocalLocker, QueueTicket, new_local_locker,
};
use s3lite_service_core::cmd::hub_ports::RemoteTargetLocks;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::dsync::{LockArgs, NetLocker};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

fn locker() -> LocalLocker {
    new_local_locker(app())
}

fn args(uid: &str, resources: &[&str]) -> LockArgs {
    LockArgs { uid: uid.to_string(), resources: resources.iter().map(|resource| resource.to_string()).collect(), owner: "node-1".to_string(), source: "test".to_string(), quorum: Some(2) }
}

fn listing_source(line: &str) -> String {
    format!("[metacache-server-pool.go:{line}:(*erasureServerPools).listingRLock()]")
}

fn listing_args(uid: &str, resource: &str, line: &str) -> LockArgs {
    LockArgs { source: listing_source(line), ..args(uid, &[resource]) }
}

fn token() -> CancellationToken {
    CancellationToken::new()
}

async fn write_lock(locker: &LocalLocker, uid: &str, resources: &[&str]) -> bool {
    locker.lock_exclusive(token(), args(uid, resources)).await.expect("lock")
}

async fn read_lock(locker: &LocalLocker, uid: &str, resource: &str) -> bool {
    locker.r_lock(token(), args(uid, &[resource])).await.expect("rlock")
}

#[tokio::test]
async fn a_write_lock_on_several_resources_is_one_group_that_blocks_every_other_lock() {
    let locker = locker();
    assert!(write_lock(&locker, "writer-1", &["bucket/a", "bucket/b"]).await);

    let held = locker.dup_lock_map();
    assert_eq!(held.len(), 2);
    let holder = &held["bucket/b"][0];
    assert!(holder.writer && holder.group, "one holder per resource, marked as part of a group");
    assert_eq!((holder.uid.as_str(), holder.owner.as_str(), holder.source.as_str(), holder.quorum), ("writer-1", "node-1", "test", 2));
    assert!(holder.timestamp > 0 && holder.time_last_refresh == holder.timestamp);

    assert!(!write_lock(&locker, "writer-2", &["bucket/b"]).await, "a second writer is refused");
    assert!(!write_lock(&locker, "writer-3", &["bucket/c", "bucket/a"]).await, "one held resource refuses the whole request");
    assert!(!read_lock(&locker, "reader-1", "bucket/a").await, "a reader is refused");
    assert!(!locker.dup_lock_map().contains_key("bucket/c"), "the refused request took nothing");

    assert!(!locker.unlock_exclusive(token(), args("someone-else", &["bucket/a", "bucket/b"])).await.unwrap(), "only the holder unlocks");
    let wrong_owner = LockArgs { owner: "node-2".to_string(), ..args("writer-1", &["bucket/a"]) };
    assert!(!locker.unlock_exclusive(token(), wrong_owner).await.unwrap(), "the owner must match when it is named");
    assert!(locker.unlock_exclusive(token(), args("writer-1", &["bucket/a", "bucket/b"])).await.unwrap());
    assert!(locker.dup_lock_map().is_empty());
    assert!(write_lock(&locker, "writer-2", &["bucket/b"]).await, "the resource is free again");
}

#[tokio::test]
async fn a_lock_without_a_quorum_and_an_unlock_without_an_owner_are_accepted() {
    let locker = locker();
    let request = LockArgs { quorum: None, ..args("writer-1", &["a"]) };
    assert!(locker.lock_exclusive(token(), request).await.unwrap());
    assert_eq!(locker.dup_lock_map()["a"][0].quorum, 0, "no quorum is stored as zero");
    let unlock = LockArgs { owner: String::new(), ..args("writer-1", &["a"]) };
    assert!(locker.unlock_exclusive(token(), unlock).await.unwrap());
}

#[tokio::test]
async fn readers_share_a_resource_and_a_writer_waits_for_the_last_of_them() {
    let locker = locker();
    for reader in ["reader-1", "reader-2", "reader-3"] {
        assert!(read_lock(&locker, reader, "bucket/a").await);
    }
    assert_eq!(locker.dup_lock_map()["bucket/a"].len(), 3);
    assert!(!write_lock(&locker, "writer-1", &["bucket/a"]).await);

    assert!(locker.r_unlock(token(), args("reader-2", &["bucket/a"])).await.unwrap());
    assert!(locker.r_unlock(token(), args("reader-2", &["bucket/a"])).await.unwrap(), "unlocking twice is not an error");
    assert!(locker.r_unlock(token(), args("nobody", &["bucket/never-held"])).await.unwrap(), "nothing held, nothing to refuse");
    assert_eq!(locker.dup_lock_map()["bucket/a"].len(), 2);
    for reader in ["reader-1", "reader-3"] {
        assert!(locker.r_unlock(token(), args(reader, &["bucket/a"])).await.unwrap());
    }
    assert!(locker.dup_lock_map().is_empty());
    assert!(write_lock(&locker, "writer-1", &["bucket/a"]).await);
}

#[tokio::test]
async fn unlocking_with_the_wrong_kind_of_unlock_is_an_error() {
    let locker = locker();
    assert!(read_lock(&locker, "reader-1", "bucket/read").await);
    assert!(write_lock(&locker, "writer-1", &["bucket/write"]).await);

    let error = locker.unlock_exclusive(token(), args("reader-1", &["bucket/read"])).await.unwrap_err();
    assert!(error.to_string().contains("unlock attempted on a read locked entity: bucket/read"), "{error}");
    let error = locker.r_unlock(token(), args("writer-1", &["bucket/write"])).await.unwrap_err();
    assert!(error.to_string().contains("RUnlock attempted on a write locked entity: bucket/write"), "{error}");
    assert!(!locker.unlock_exclusive(token(), args("writer-1", &["bucket/never-held"])).await.unwrap());
    let held = locker.dup_lock_map();
    assert_eq!((held["bucket/read"].len(), held["bucket/write"].len()), (1, 1), "the refused unlocks removed nothing");
}

#[tokio::test]
async fn a_resource_named_twice_is_locked_once() {
    let locker = locker();
    assert!(write_lock(&locker, "writer-1", &["a", "a"]).await);
    let held = locker.dup_lock_map();
    assert_eq!(held.len(), 1);
    assert!(!held["a"][0].group, "one resource is no group");
    assert!(locker.refresh(token(), args("writer-1", &[])).await.unwrap());
    assert!(locker.unlock_exclusive(token(), args("writer-1", &["a", "a"])).await.unwrap());
    assert!(locker.dup_lock_map().is_empty());
    assert!(!locker.force_unlock(token(), args("writer-1", &[])).await.unwrap(), "no uid is left to force");
}

#[tokio::test]
async fn requests_that_name_too_many_or_too_few_resources_are_refused_with_an_error() {
    let locker = locker();
    let many: Vec<String> = (0..1001).map(|index| format!("resource-{index}")).collect();
    let too_many = LockArgs { resources: many, ..args("uid", &[]) };
    let error = locker.lock_exclusive(token(), too_many.clone()).await.unwrap_err();
    assert!(error.to_string().contains("localLocker.Lock called with more than 1000 resources"), "{error}");
    let error = locker.unlock_exclusive(token(), too_many).await.unwrap_err();
    assert!(error.to_string().contains("localLocker.Unlock called with more than 1000 resources"), "{error}");
    let thousand = LockArgs { resources: (0..1000).map(|index| format!("resource-{index}")).collect(), ..args("uid", &[]) };
    assert!(locker.lock_exclusive(token(), thousand).await.unwrap(), "exactly the limit is fine");

    let error = locker.r_lock(token(), args("uid", &["a", "b"])).await.unwrap_err();
    assert!(error.to_string().contains("RLock called with more than one resource"), "{error}");
    let error = locker.r_unlock(token(), args("uid", &[])).await.unwrap_err();
    assert!(error.to_string().contains("RUnlock called with 0 resources, want one"), "{error}");
}

#[tokio::test]
async fn canceled_requests_are_refused_before_they_change_anything() {
    let locker = locker();
    let canceled = token();
    canceled.cancel();
    let error = locker.lock_exclusive(canceled.clone(), args("uid", &["a"])).await.unwrap_err();
    assert!(error.to_string().contains("context canceled"), "{error}");
    let error = locker.r_lock(canceled.clone(), args("uid", &["a"])).await.unwrap_err();
    assert!(error.to_string().contains("context canceled"), "{error}");
    assert!(locker.refresh(canceled.clone(), args("uid", &[])).await.is_err());
    assert!(locker.force_unlock(canceled, args("uid", &[])).await.is_err());
    assert!(locker.dup_lock_map().is_empty());
}

#[tokio::test]
async fn refresh_stamps_every_resource_of_the_uid_and_knows_no_other() {
    let locker = locker();
    assert!(!locker.refresh(token(), args("unknown", &[])).await.unwrap());
    assert!(write_lock(&locker, "writer-1", &["a", "b"]).await);
    assert!(read_lock(&locker, "reader-1", "c").await);
    assert!(read_lock(&locker, "reader-2", "c").await);
    let before = locker.dup_lock_map();
    tokio::time::sleep(Duration::from_millis(5)).await;
    assert!(locker.refresh(token(), args("writer-1", &[])).await.unwrap());
    assert!(locker.refresh(token(), args("reader-2", &[])).await.unwrap());
    let after = locker.dup_lock_map();
    for resource in ["a", "b"] {
        assert!(after[resource][0].time_last_refresh > before[resource][0].time_last_refresh, "{resource} was refreshed");
    }
    let stamp = |map: &LocalLockMap, uid: &str| map["c"].iter().find(|holder| holder.uid == uid).unwrap().time_last_refresh;
    assert_eq!(stamp(&after, "reader-1"), stamp(&before, "reader-1"), "another reader of the resource is not refreshed");
    assert!(stamp(&after, "reader-2") > stamp(&before, "reader-2"));
}

#[tokio::test]
async fn a_forced_unlock_by_uid_releases_every_resource_of_the_uid() {
    let locker = locker();
    assert!(write_lock(&locker, "writer-1", &["a", "b"]).await);
    assert!(read_lock(&locker, "reader-1", "c").await);
    assert!(read_lock(&locker, "reader-2", "c").await);
    assert!(!locker.force_unlock(token(), args("unknown", &[])).await.unwrap());
    assert!(locker.force_unlock(token(), args("writer-1", &[])).await.unwrap());
    assert!(locker.force_unlock(token(), args("reader-1", &[])).await.unwrap());
    let held = locker.dup_lock_map();
    assert_eq!(held.keys().collect::<Vec<_>>(), ["c"], "only the other reader still holds");
    assert_eq!(held["c"][0].uid, "reader-2");
    assert!(!locker.force_unlock(token(), args("writer-1", &[])).await.unwrap(), "a released uid is unknown");
}

#[tokio::test]
async fn a_forced_unlock_by_resource_releases_whoever_holds_it() {
    let locker = locker();
    assert!(write_lock(&locker, "writer-1", &["a", "b"]).await);
    assert!(read_lock(&locker, "reader-1", "c").await);
    assert!(read_lock(&locker, "reader-2", "c").await);
    assert!(write_lock(&locker, "writer-2", &["d"]).await);
    assert!(locker.force_unlock(token(), args("", &["a", "c", "never-held"])).await.unwrap());
    let held = locker.dup_lock_map();
    let mut names: Vec<&String> = held.keys().collect();
    names.sort();
    assert_eq!(names, ["b", "d"]);
    assert!(locker.refresh(token(), args("writer-1", &[])).await.unwrap(), "the group keeps its other resource");
    assert!(locker.force_unlock(token(), args("writer-1", &[])).await.unwrap());
    assert!(!locker.dup_lock_map().contains_key("b"));
    assert!(!locker.refresh(token(), args("reader-1", &[])).await.unwrap(), "released holders have no index entry left");
}

#[tokio::test]
async fn expiry_drops_the_entries_that_were_not_refreshed_and_counts_the_rest() {
    let locker = locker();
    assert_eq!(locker.stats().total, 0);
    assert!(locker.stats().last_cleanup.is_none());
    assert!(write_lock(&locker, "writer-stale", &["stale-write"]).await);
    assert!(write_lock(&locker, "writer-stale-group", &["stale-a", "stale-b"]).await);
    assert!(read_lock(&locker, "reader-stale", "mixed").await);
    assert!(read_lock(&locker, "reader-fresh", "mixed").await);
    assert!(read_lock(&locker, "reader-fresh-2", "fresh-read").await);
    assert!(write_lock(&locker, "writer-fresh", &["fresh-write"]).await);
    tokio::time::sleep(Duration::from_millis(60)).await;
    for uid in ["reader-fresh", "reader-fresh-2", "writer-fresh"] {
        assert!(locker.refresh(token(), args(uid, &[])).await.unwrap());
    }

    locker.expire_old_locks(Duration::from_millis(30));

    let held = locker.dup_lock_map();
    let mut names: Vec<&String> = held.keys().collect();
    names.sort();
    assert_eq!(names, ["fresh-read", "fresh-write", "mixed"]);
    assert_eq!(held["mixed"].len(), 1);
    assert_eq!(held["mixed"][0].uid, "reader-fresh");
    let stats = locker.stats();
    assert_eq!((stats.total, stats.reads, stats.writes, stats.lock_queue, stats.locks_abandoned), (3, 2, 1, 0, 0));
    assert!(stats.last_cleanup.is_some());
    assert!(!locker.refresh(token(), args("reader-stale", &[])).await.unwrap(), "expired holders are forgotten");
    assert!(write_lock(&locker, "writer-new", &["stale-write", "stale-a", "stale-b"]).await, "expired resources are free");
}

#[tokio::test]
async fn the_locker_names_itself_by_the_local_endpoint_and_is_always_online() {
    let state = app();
    *state.cells.rt.srv_host.write() = "127.0.0.1".to_string();
    let locker: Box<dyn NetLocker> = Box::new(new_local_locker(state));
    assert_eq!(locker.string(), "http://127.0.0.1:9000");
    assert!(locker.is_online() && locker.is_local());
    assert!(locker.close().is_ok());
}

#[tokio::test]
async fn the_net_locker_view_answers_like_the_locker_itself() {
    let locker: Box<dyn NetLocker> = Box::new(self::locker());
    assert!(locker.lock_exclusive(token(), args("writer", &["a"])).await.unwrap());
    assert!(!locker.r_lock(token(), args("reader", &["a"])).await.unwrap());
    assert!(locker.refresh(token(), args("writer", &[])).await.unwrap());
    assert!(locker.unlock_exclusive(token(), args("writer", &["a"])).await.unwrap());
    assert!(locker.r_lock(token(), args("reader", &["a"])).await.unwrap());
    assert!(locker.r_unlock(token(), args("reader", &["a"])).await.unwrap());
    assert!(locker.lock_exclusive(token(), args("writer", &["a"])).await.unwrap());
    assert!(locker.force_unlock(token(), args("writer", &[])).await.unwrap());
}

/// Entries of the wait queue: a request that finds more than the limit queued is refused at once.
fn fill_queue(locker: &LocalLocker) -> Vec<QueueTicket<'_>> {
    (0..=1000).map(|_| locker.wait_queue().enter()).collect()
}

#[tokio::test]
async fn requests_are_refused_while_the_lock_queue_is_over_its_limit() {
    let locker = locker();
    let tickets = fill_queue(&locker);
    assert!(locker.wait_queue().is_overloaded());
    assert_eq!(locker.stats().lock_queue, 1001);
    assert!(!write_lock(&locker, "writer", &["a"]).await);
    assert!(!read_lock(&locker, "reader", "a").await);
    drop(tickets);
    assert_eq!(locker.wait_queue().queued(), 0);
    assert!(write_lock(&locker, "writer", &["a"]).await, "the queue is short again");
}

#[tokio::test]
async fn a_queue_at_its_limit_still_serves() {
    let locker = locker();
    let tickets: Vec<_> = (0..1000).map(|_| locker.wait_queue().enter()).collect();
    assert!(!locker.wait_queue().is_overloaded());
    assert!(write_lock(&locker, "writer", &["a"]).await);
    drop(tickets);
}

#[tokio::test]
async fn a_writer_waits_once_for_a_listing_read_that_ends_meanwhile() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "bucket/object", "412")).await.unwrap());
    let waiting = locker.lock_exclusive(token(), args("writer", &["bucket/object"]));
    let release = async { locker.r_unlock(token(), args("listing", &["bucket/object"])).await.unwrap() };
    let (granted, released) = tokio::join!(waiting, release);
    assert!(released);
    assert!(granted.unwrap(), "the listing finished within the wait");
    assert!(locker.dup_lock_map()["bucket/object"][0].writer);
}

#[tokio::test]
async fn a_writer_is_refused_when_the_listing_read_outlasts_the_wait() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "bucket/object", "412")).await.unwrap());
    assert!(!write_lock(&locker, "writer", &["bucket/object"]).await);
    assert_eq!(locker.dup_lock_map()["bucket/object"].len(), 1, "the listing read keeps its lock");
}

#[tokio::test]
async fn a_writer_does_not_wait_for_reads_that_are_not_listing_recovery() {
    let locker = locker();
    let sources = [
        ("ordinary", "test".to_string()),
        ("no line", listing_source("")),
        ("leading zero", listing_source("0412")),
        ("not a number", listing_source("41x")),
        ("another function", "[metacache-server-pool.go:412:(*erasureServerPools).listingRLocx()]".to_string()),
    ];
    for (index, (what, source)) in sources.into_iter().enumerate() {
        let resource = format!("bucket/object-{index}");
        let reader = LockArgs { source, ..args("reader", &[&resource]) };
        assert!(locker.r_lock(token(), reader).await.unwrap());
        let waiting = locker.lock_exclusive(token(), args("writer", &[&resource]));
        let release = async { locker.r_unlock(token(), args("reader", &[&resource])).await.unwrap() };
        let (granted, _) = tokio::join!(waiting, release);
        assert!(!granted.unwrap(), "{what}: refused at once, the release came too late");
    }
}

#[tokio::test]
async fn a_writer_does_not_wait_for_a_mix_of_a_listing_read_and_another_read() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "r", "9")).await.unwrap());
    assert!(read_lock(&locker, "ordinary", "r").await);
    let waiting = locker.lock_exclusive(token(), args("writer", &["r"]));
    let release = async {
        locker.r_unlock(token(), args("listing", &["r"])).await.unwrap();
        locker.r_unlock(token(), args("ordinary", &["r"])).await.unwrap();
    };
    let (granted, ()) = tokio::join!(waiting, release);
    assert!(!granted.unwrap());
}

#[tokio::test]
async fn only_a_single_resource_writer_waits_for_a_listing_read() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "a", "7")).await.unwrap());
    let waiting = locker.lock_exclusive(token(), args("writer", &["a", "b"]));
    let release = async { locker.r_unlock(token(), args("listing", &["a"])).await.unwrap() };
    let (granted, _) = tokio::join!(waiting, release);
    assert!(!granted.unwrap(), "a group lock is refused at once");
}

#[tokio::test]
async fn a_listing_read_waits_once_for_the_writer_that_blocks_it() {
    let locker = locker();
    assert!(write_lock(&locker, "writer", &["bucket/object"]).await);
    let waiting = locker.r_lock(token(), listing_args("listing", "bucket/object", "412"));
    let release = async { locker.unlock_exclusive(token(), args("writer", &["bucket/object"])).await.unwrap() };
    let (granted, released) = tokio::join!(waiting, release);
    assert!(released);
    assert!(granted.unwrap(), "the writer finished within the wait");
}

#[tokio::test]
async fn a_listing_read_is_refused_when_the_writer_outlasts_the_wait() {
    let locker = locker();
    assert!(write_lock(&locker, "writer", &["bucket/object"]).await);
    assert!(!locker.r_lock(token(), listing_args("listing", "bucket/object", "412")).await.unwrap());
    assert!(!read_lock(&locker, "ordinary", "bucket/object").await, "an ordinary reader is refused without waiting");
}

#[tokio::test]
async fn a_waiting_request_ends_with_an_error_when_it_is_canceled() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "a", "7")).await.unwrap());
    let canceled = token();
    let waiting_writer = locker.lock_exclusive(canceled.clone(), args("writer", &["a"]));
    let cancel = async { canceled.cancel() };
    let (outcome, ()) = tokio::join!(waiting_writer, cancel);
    assert!(outcome.unwrap_err().to_string().contains("context canceled"));

    let other = locker_with_writer("b").await;
    let canceled = token();
    let waiting_reader = other.r_lock(canceled.clone(), listing_args("listing", "b", "7"));
    let cancel = async { canceled.cancel() };
    let (outcome, ()) = tokio::join!(waiting_reader, cancel);
    assert!(outcome.unwrap_err().to_string().contains("context canceled"));
}

async fn locker_with_writer(resource: &str) -> LocalLocker {
    let locker = locker();
    assert!(write_lock(&locker, "writer-0", &[resource]).await);
    locker
}

#[tokio::test]
async fn a_request_that_waited_is_refused_when_the_queue_filled_up_meanwhile() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "a", "7")).await.unwrap());
    let waiting_writer = locker.lock_exclusive(token(), args("writer", &["a"]));
    let (outcome, tickets) = tokio::join!(waiting_writer, async { fill_queue(&locker) });
    assert!(!outcome.unwrap());
    drop(tickets);

    let other = locker_with_writer("b").await;
    let waiting_reader = other.r_lock(token(), listing_args("listing", "b", "7"));
    let release = async {
        other.unlock_exclusive(token(), args("writer-0", &["b"])).await.unwrap();
        fill_queue(&other)
    };
    let (outcome, tickets) = tokio::join!(waiting_reader, release);
    assert!(!outcome.unwrap(), "the writer is gone, but the queue is over its limit");
    drop(tickets);
}

#[tokio::test]
async fn at_most_sixty_four_requests_wait_for_listing_recoveries_at_once() {
    let locker = locker();
    assert!(locker.r_lock(token(), listing_args("listing", "hot", "7")).await.unwrap());
    let writers: Vec<_> = (0..70).map(|index| locker.lock_exclusive(token(), args(&format!("writer-{index}"), &["hot"]))).collect();
    let release = async { locker.r_unlock(token(), args("listing", &["hot"])).await.unwrap() };
    let (outcomes, released) = tokio::join!(futures::future::join_all(writers), release);
    assert!(released);
    let granted = outcomes.into_iter().filter(|outcome| *outcome.as_ref().unwrap()).count();
    assert_eq!(granted, 1, "the first waiter to look again takes the resource, the others find it taken");

    let hot = locker_with_writer("busy").await;
    let readers: Vec<_> = (0..70).map(|index| hot.r_lock(token(), listing_args(&format!("late-{index}"), "busy", "9"))).collect();
    let (outcomes, ()) = tokio::join!(futures::future::join_all(readers), async {
        hot.unlock_exclusive(token(), args("writer-0", &["busy"])).await.unwrap();
    });
    let granted = outcomes.into_iter().filter(|outcome| *outcome.as_ref().unwrap()).count();
    assert_eq!(granted, 64, "the waiters are admitted up to the limit; the others were refused at once");
}
