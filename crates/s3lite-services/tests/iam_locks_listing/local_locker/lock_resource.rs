use s3lite_services::cmd::*;
use s3lite_services::internal::dsync::{LockArgs, NetLocker};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

fn app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

pub(super) fn locker() -> LocalLocker {
    new_local_locker(app())
}

pub(super) fn args(uid: &str, resources: &[&str]) -> LockArgs {
    LockArgs { uid: uid.to_string(), resources: resources.iter().map(|resource| resource.to_string()).collect(), owner: "node-1".to_string(), source: "test".to_string(), quorum: Some(2) }
}

pub(super) fn listing_source(line: &str) -> String {
    format!("[metacache-server-pool.go:{line}:(*erasureServerPools).listingRLock()]")
}

pub(super) fn listing_args(uid: &str, resource: &str, line: &str) -> LockArgs {
    LockArgs { source: listing_source(line), ..args(uid, &[resource]) }
}

pub(super) fn token() -> CancellationToken {
    CancellationToken::new()
}

pub(super) async fn write_lock(locker: &LocalLocker, uid: &str, resources: &[&str]) -> bool {
    locker.lock_exclusive(token(), args(uid, resources)).await.expect("lock")
}

pub(super) async fn read_lock(locker: &LocalLocker, uid: &str, resource: &str) -> bool {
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
