//! The purge barrier rules that decide without any drive: what a record says, where it lives, which request the
//! barrier may reject, which purge it must remember, and what one pass of the sweeper does with a record.
use super::*;
use crate::internal::bucket::replication;
use s3lite_time::Timestamp;

const RETENTION_NANOS: i64 = 30 * 24 * 3600 * 1_000_000_000;

fn options(marker: bool, replication_request: bool, version_id: &str) -> ObjectOptions {
    ObjectOptions { delete_marker: marker, replication_request, version_id: version_id.to_string(), ..Default::default() }
}

fn marker_info(status: &replication::VersionPurgeStatusType) -> ObjectInfo {
    ObjectInfo { delete_marker: true, version_purge_status: status.clone(), ..Default::default() }
}

#[test]
fn a_record_keeps_every_field_it_writes_and_a_body_that_is_not_a_record_is_an_error() {
    let record = PurgeRecord::new("photos/one.jpg", "aaaa-bbbb", 1_700_000_000_000_000_000);
    assert!(!record.confirmed, "a fresh record has not seen every drive without the version");
    let body = record.encode();
    assert_eq!(PurgeRecord::decode(&body).unwrap(), record, "the body round-trips");
    // the field names on disk are the reference ones: a reader of the older node must find them
    let text = String::from_utf8(body.clone()).unwrap();
    for name in ["\"object\"", "\"versionId\"", "\"purgedAt\"", "\"confirmed\""] {
        assert!(text.contains(name), "{name} is written as {text}");
    }
    assert!(PurgeRecord::decode(b"not a record").is_err(), "a broken body is an error, not a default record");
    assert!(PurgeRecord::decode(&[]).is_err(), "no body at all is an error");
}

#[test]
fn the_sweeper_verifies_an_unconfirmed_record_and_reclaims_a_confirmed_one_only_after_the_retention() {
    let purged_at = 1_700_000_000_000_000_000;
    let unconfirmed = PurgeRecord { purged_at, ..PurgeRecord::new("o", "v", purged_at) };
    // an unconfirmed record is never reclaimed: its heal has not converged
    assert_eq!(unconfirmed.action(purged_at), SweepAction::Verify);
    assert_eq!(unconfirmed.action(purged_at + RETENTION_NANOS * 4), SweepAction::Verify);

    let confirmed = PurgeRecord { confirmed: true, ..unconfirmed.clone() };
    assert_eq!(confirmed.action(purged_at), SweepAction::Keep, "the record was just written");
    // the retention is exclusive: exactly at the horizon the record still rejects a late creation
    assert_eq!(confirmed.action(purged_at + RETENTION_NANOS), SweepAction::Keep);
    assert_eq!(confirmed.action(purged_at + RETENTION_NANOS + 1), SweepAction::Reclaim, "one nanosecond later it is gone");
    // a record whose clock ran ahead of the caller is not reclaimed by an underflow
    assert_eq!(confirmed.action(purged_at - RETENTION_NANOS), SweepAction::Keep);
}

#[test]
fn the_records_of_a_bucket_live_under_its_system_prefix_and_the_object_name_is_hashed() {
    assert_eq!(purge_record_prefix("data"), "buckets/data/.purged-markers/");
    let path = purge_record_path("data", "a/b c#d", "v-1");
    assert!(path.starts_with("buckets/data/.purged-markers/"), "{path}");
    let hashed = path.trim_start_matches("buckets/data/.purged-markers/");
    let (name_hash, version_id) = hashed.split_once('/').expect("the hash and the version id");
    assert_eq!(version_id, "v-1", "the version the record answers for names the record");
    assert_eq!(name_hash.len(), 64, "the object name is a sha256 hex digest: it can hold any character");
    assert_eq!(name_hash, hex::encode(sha2::Sha256::digest(b"a/b c#d")));
    // a different object of the same version is a different record, and so is another version of one object
    assert_ne!(path, purge_record_path("data", "a/b c#e", "v-1"));
    assert_ne!(path, purge_record_path("data", "a/b c#d", "v-2"));
    assert_ne!(path, purge_record_path("other", "a/b c#d", "v-1"));
}

#[test]
fn only_a_replicated_creation_of_an_addressable_marker_can_be_rejected() {
    assert!(!creation_barred(&options(true, false, "v-1")), "an ordinary delete is not a replicated creation");
    assert!(!creation_barred(&options(false, true, "v-1")), "a replicated delete of an object, not a marker");
    assert!(!creation_barred(&options(true, true, "")), "the latest marker has no version to answer for");
    assert!(!creation_barred(&options(true, true, NULL_VERSION_ID)), "the null id is reused by later null markers");
    assert!(creation_barred(&options(true, true, "v-1")), "a replicated marker creation with its own VersionID");
}

#[test]
fn a_purge_is_recorded_only_when_the_marker_is_really_gone() {
    assert!(!records_purge(false, &marker_info(&replication::VersionPurgeStatusType::default())), "not a purge at all");
    let object = ObjectInfo { delete_marker: false, ..Default::default() };
    assert!(!records_purge(true, &object), "a purge of a version that is not a marker leaves no barrier");
    // a purge still waiting for its replication may still bring the marker back: the barrier is written later
    assert!(!records_purge(true, &marker_info(&replication::VERSION_PURGE_PENDING)));
    assert!(!records_purge(true, &marker_info(&replication::VERSION_PURGE_FAILED)));
    assert!(records_purge(true, &marker_info(&replication::VERSION_PURGE_COMPLETE)));
    assert!(records_purge(true, &marker_info(&replication::VersionPurgeStatusType::default())), "no replication involved");
}

#[test]
fn the_barrier_is_kept_by_a_replication_configuration_or_by_a_received_purge() {
    assert!(!keeps_barrier(false, false), "a bucket that replicates nothing needs no record");
    assert!(keeps_barrier(true, false), "a replicated bucket records every purge");
    assert!(keeps_barrier(false, true), "the target of a one-way replication has no configuration yet it is the side a late creation arrives at");
    assert!(keeps_barrier(true, true));
}

#[test]
fn a_rejected_creation_is_answered_as_done_with_the_identity_of_the_marker() {
    let mut options = options(true, true, "v-9");
    options.m_time = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let answer = barred_creation("dir/inner__XLDIR__", &options);
    assert!(answer.delete_marker, "the answer is a marker");
    assert_eq!(answer.version_id, "v-9", "the caller learns which version it did not write");
    assert_eq!(answer.name, "dir/inner/", "the encoded name is decoded back for the answer");
    assert_eq!(answer.mod_time, options.m_time, "the marker keeps the time the creation asked for");
    assert!(answer.e_tag.is_empty() && answer.size == 0, "a marker carries no contents");
}

#[test]
fn the_purge_time_is_a_unix_time_in_nanoseconds() {
    let first = unix_nanos();
    assert!(first > 1_700_000_000_000_000_000, "{first} is nanoseconds, not seconds");
    assert!(unix_nanos() >= first, "two reads of the clock do not go back");
}

// --------------------------------------------------------------------------- the barrier over the drives

use crate::erasure_server_pool::pool_fixture_tests::*;
use s3lite_types::cmd::StorageError;

const BODY: &[u8] = b"the bytes a client wrote";
const RECORDED: &str = "album/one.jpg";
const FRESH: &str = "album/fresh.jpg";
/// A version id no drive of the node holds, and one no record was written for.
const V_FRESH: &str = "11111111-1111-4111-8111-111111111111";
const V_BARRIER: &str = "22222222-2222-4222-8222-222222222222";
/// One version id per sweeper test, so that no record of one pass answers for the name of another.
const V_OLD: &str = "33333333-3333-4333-8333-333333333331";
const V_RECENT: &str = "44444444-4444-4444-8444-444444444441";
const V_UNCONFIRMED: &str = "55555555-5555-4555-8555-555555555551";
const V_DAMAGED: &str = "66666666-6666-4666-8666-666666666661";
/// A bucket this node never loaded: its metadata has to come off the drives.
const UNREADABLE_BUCKET: &str = "vault";
/// A second bucket of the node, so that a sweep has another bucket to take after the first one.
const OTHER_BUCKET: &str = "album";
const DAY_NANOS: i64 = 24 * 3600 * 1_000_000_000;

/// The record of one version as the drives of the node hold it, or none when the barrier wrote nothing.
async fn stored_record(pools: &ErasureServerPools, bucket: &str, object: &str, version_id: &str) -> Option<PurgeRecord> {
    match read_config(&Ctx::background(), pools, &purge_record_path(bucket, object, version_id)).await {
        Ok(buffer) => Some(PurgeRecord::decode(&buffer).expect("a record the sweeper can read")),
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => None,
        Err(error) => panic!("the record cannot be read: {error:#}"),
    }
}

/// The record the sweeper is asked about, written by the node that purged the version.
async fn store_record(pools: &ErasureServerPools, bucket: &str, record: &PurgeRecord) {
    let path = purge_record_path(bucket, record.object.as_str(), record.version_id.as_str());
    save_config(&Ctx::background(), pools, &path, &record.encode()).await.expect("a record is stored under the system prefix");
}

/// A version of the name written by a client of a versioned bucket.
async fn write_version(pools: &ErasureServerPools, bucket: &str, object: &str) -> ObjectInfo {
    let mut body = body_of(BODY);
    pools.put_object(&Ctx::background(), ObjectRef::new(bucket, object), &mut body, ObjectOptions { versioned: true, ..Default::default() }).await.expect("a version written into the pools")
}

/// The delete marker that hiding the name leaves behind, with the version id the peer addresses.
async fn hide(pools: &ErasureServerPools, bucket: &str, object: &str) -> ObjectInfo {
    pools.delete_object(&Ctx::background(), bucket, object, ObjectOptions { versioned: true, ..Default::default() }).await.expect("hiding a name of a versioned bucket leaves a marker")
}

/// The delete of one named version as a client of the S3 layer asks it: a version delete, never a purge.
async fn remove_version(pools: &ErasureServerPools, bucket: &str, object: &str, version_id: &str) {
    pools.delete_object(&Ctx::background(), bucket, object, ObjectOptions { versioned: true, version_id: version_id.to_string(), ..Default::default() }).await.expect("a version of a versioned bucket is removed");
}

/// The delete of one named version, as the pools layer of the node answers it under the barrier.
async fn purge(pools: &ErasureServerPools, bucket: &str, object: &str, version_id: &str, received: bool) -> Result<ObjectInfo> {
    pools.delete_object_with_barrier(&Ctx::background(), bucket, object, ObjectOptions { versioned: true, version_id: version_id.to_string(), replication_request: received, ..Default::default() }).await
}

/// The creation of a marker with one version id, as the peer of a replication sends it.
fn creation(version_id: &str) -> ObjectOptions {
    ObjectOptions { versioned: true, version_id: version_id.to_string(), delete_marker: true, replication_request: true, ..Default::default() }
}

/// The refusal of a delete, taken out of the answer without asking the object to be printable.
fn refused(answer: Result<ObjectInfo>) -> Error {
    match answer {
        Ok(info) => panic!("the delete was answered with {info:?} although it had to be refused"),
        Err(error) => error,
    }
}

/// The versions of a name the node answers, as the S3 layer of a client reads them.
async fn versions_of(pools: &ErasureServerPools, object: &str) -> Vec<ObjectInfo> {
    let args = ListVersionsArgs { bucket: WRITABLE_BUCKET, prefix: object, marker: "", version_marker: "", delimiter: "", max_keys: 100 };
    pools.list_object_versions(&Ctx::background(), args).await.expect("the versions of the name").objects
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_a_peer_sent_is_remembered_and_the_late_creation_of_that_marker_is_answered_as_done() {
    let (pools, _) = writable_pools(1, 4);
    write_version(&pools, WRITABLE_BUCKET, RECORDED).await;
    let marker = hide(&pools, WRITABLE_BUCKET, RECORDED).await;

    let removed = purge(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id, true).await.expect("the purge of the marker a peer sent");
    assert!(removed.delete_marker, "the version the peer purged was a delete marker");

    let record = stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await.expect("a purge that a peer can undo is remembered");
    assert_eq!((record.object.as_str(), record.version_id.as_str(), record.confirmed), (RECORDED, marker.version_id.as_str(), false), "the record names the version and waits for the sweeper to confirm it");
    assert!(record.purged_at > 0 && record.purged_at <= unix_nanos(), "the record carries the time of the purge, which starts the retention");

    let answered = pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, RECORDED, creation(&marker.version_id)).await.expect("the late creation is answered, not refused");
    assert!(answered.delete_marker && answered.version_id == marker.version_id && answered.name == RECORDED, "the barrier answers the creation with the identity of the marker it refused: {answered:?}");

    let listed = versions_of(&pools, RECORDED).await;
    assert_eq!(listed.iter().filter(|entry| entry.delete_marker).count(), 0, "the refused creation wrote no marker on any drive: {listed:?}");
    assert_eq!(listed.len(), 1, "only the version the client wrote is left: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_nothing_can_bring_back_leaves_no_record_and_a_creation_the_barrier_has_not_seen_is_made() {
    let (pools, _) = writable_pools(1, 4);
    write_version(&pools, WRITABLE_BUCKET, RECORDED).await;
    let marker = hide(&pools, WRITABLE_BUCKET, RECORDED).await;

    // the bucket carries no replication set and the purge came from a client: nothing can bring the marker back
    let removed = purge(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id, false).await.expect("the purge of the marker a client asked for");
    assert!(removed.delete_marker, "the purge removed the marker");
    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await.is_none(), "a purge no peer can repeat pays for no barrier");

    let made = pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, FRESH, creation(V_FRESH)).await.expect("a creation of a marker nobody purged is made");
    assert!(made.delete_marker && made.version_id == V_FRESH, "the marker is made with the version it arrived with: {made:?}");
    assert!(stored_record(&pools, WRITABLE_BUCKET, FRESH, V_FRESH).await.is_none(), "a creation is no purge: it leaves no record of its own");

    let listed = versions_of(&pools, FRESH).await;
    assert_eq!(listed.len(), 1, "the creation the barrier let through is on the drives: {listed:?}");
    assert!(listed[0].delete_marker, "it is the marker the peer asked for: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_barrier_refuses_a_creation_whose_record_the_drives_cannot_answer_for() {
    let unreadable = purge_record_path(WRITABLE_BUCKET, RECORDED, V_BARRIER);
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.raw_read_failure = Some((unreadable.clone(), StorageError::FileCorrupt));
    });

    let error = refused(pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, RECORDED, creation(V_BARRIER)).await);
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt), "the barrier answers with the read failure, it does not guess that the record is absent: {error:#}");
    let listed = versions_of(&pools, RECORDED).await;
    assert!(listed.is_empty(), "a creation the barrier could not judge wrote nothing: {listed:?}");
}
// --------------------------------------------------------------------------- the sweeper over the drives

/// A record written long enough ago that a confirmed one is already past its retention.
fn long_ago() -> i64 {
    unix_nanos() - RETENTION_NANOS - DAY_NANOS
}

/// The record of one version as the sweeper is handed it: confirmed or not, and aged as the test asks.
fn record_of(object: &str, version_id: &str, purged_at: i64, confirmed: bool) -> PurgeRecord {
    PurgeRecord { object: object.to_string(), version_id: version_id.to_string(), purged_at, confirmed }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_confirms_a_purge_no_drive_holds_any_more_and_then_only_keeps_it() {
    let (pools, _) = writable_pools(1, 4);
    write_version(&pools, WRITABLE_BUCKET, RECORDED).await;
    let marker = hide(&pools, WRITABLE_BUCKET, RECORDED).await;
    purge(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id, true).await.expect("the purge of the marker");
    let written = stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await.expect("the purge is remembered");

    sweep_purged_markers(&Ctx::background(), &pools).await;

    let confirmed = stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await.expect("the record of a purge is never dropped by the confirmation");
    assert!(confirmed.confirmed, "every drive of the pool lacks the version, so the heal has converged");
    assert_eq!(confirmed.purged_at, written.purged_at, "the time of the purge, not of the confirmation, starts the retention");

    sweep_purged_markers(&Ctx::background(), &pools).await;
    assert_eq!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, &marker.version_id).await, Some(confirmed), "a confirmed record inside its retention is left exactly as it is");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_reclaims_a_confirmed_record_only_after_its_retention_and_leaves_the_records_it_cannot_use() {
    let (pools, _) = writable_pools(1, 4);
    let (old, recent, unconfirmed_old, damaged) = ("album/old.jpg", "album/recent.jpg", "album/unconfirmed.jpg", "album/damaged.jpg");
    store_record(&pools, WRITABLE_BUCKET, &record_of(old, V_OLD, long_ago(), true)).await;
    store_record(&pools, WRITABLE_BUCKET, &record_of(recent, V_RECENT, unix_nanos() - DAY_NANOS, true)).await;
    store_record(&pools, WRITABLE_BUCKET, &record_of(unconfirmed_old, V_UNCONFIRMED, long_ago(), false)).await;
    let damaged_path = purge_record_path(WRITABLE_BUCKET, damaged, V_DAMAGED);
    save_config(&Ctx::background(), &*pools, &damaged_path, b"not a record").await.expect("a body that is not a record");

    sweep_purged_markers(&Ctx::background(), &pools).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, old, V_OLD).await.is_none(), "a confirmed record past its retention is reclaimed");
    assert!(stored_record(&pools, WRITABLE_BUCKET, recent, V_RECENT).await.is_some(), "a confirmed record inside its retention still rejects a late creation");
    let healed = stored_record(&pools, WRITABLE_BUCKET, unconfirmed_old, V_UNCONFIRMED).await.expect("age alone never reclaims an unconfirmed record");
    assert!(healed.confirmed, "its version is gone from every drive, so this pass confirms it");
    assert_eq!(read_config(&Ctx::background(), &*pools, &damaged_path).await.expect("a body that is not a record is left for a human").as_slice(), b"not a record".as_slice());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_does_not_confirm_a_purge_while_a_drive_still_holds_the_version() {
    let (pools, _) = writable_pools(1, 4);
    let version = write_version(&pools, WRITABLE_BUCKET, RECORDED).await.version_id;
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, &version, unix_nanos(), false)).await;

    sweep_purged_markers(&Ctx::background(), &pools).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, &version).await.expect("an unconfirmed record is never dropped");
    assert!(!left.confirmed, "a copy of the version is still on the drives, so the heal has not converged");

    // the copy is gone now: the same record is confirmed by the next pass
    remove_version(&pools, WRITABLE_BUCKET, RECORDED, &version).await;
    sweep_purged_markers(&Ctx::background(), &pools).await;
    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, &version).await.expect("the record stays until its retention ends").confirmed, "with no copy left, the heal has converged");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_a_canceled_request_changes_no_record() {
    let (pools, _) = writable_pools(1, 4);
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, V_FRESH, unix_nanos(), false)).await;
    let canceled = Ctx::background();
    canceled.cancel();

    sweep_purged_markers(&canceled, &pools).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.expect("a canceled sweep writes no record of its own");
    assert!(!left.confirmed, "the canceled sweep verified nothing, so the record still waits for a pass that finished");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_verification_whose_request_ended_before_the_lock_of_the_name_is_taken_judges_nothing() {
    let (pools, _) = writable_pools(1, 4);
    let path = purge_record_path(WRITABLE_BUCKET, RECORDED, V_FRESH);
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, V_FRESH, unix_nanos(), false)).await;
    // the scanner that runs the sweep is told to stop; a verification already reached for a name of the bucket still runs
    let ended = Ctx::background();
    ended.cancel();

    verify_purged(&ended, &pools, WRITABLE_BUCKET, &path, record_of(RECORDED, V_FRESH, unix_nanos(), false)).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.expect("a verification that never started writes no record");
    assert!(!left.confirmed, "no drive holds the version, yet a pass whose request ended makes no claim about it");
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, RECORDED);
    let taken = lock.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await;
    assert!(taken.is_ok(), "the pass that never took the lock of the name left it for the next one");
    if let Ok(context) = taken {
        lock.unlock_exclusive(context);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_a_node_whose_drives_answer_nothing_for_its_buckets_leaves_every_record_alone() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        drive.volume_listing_failure = Some(StorageError::VolumeAccessDenied);
    });
    let written = record_of(RECORDED, V_FRESH, long_ago(), true);
    store_record(&pools, WRITABLE_BUCKET, &written).await;

    sweep_purged_markers(&Ctx::background(), &pools).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.expect("a sweep that never learned the buckets touched no record");
    assert_eq!(left, written, "a confirmed record past its retention would have been reclaimed: the pass stopped before it read a single one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_a_bucket_whose_records_the_drives_cannot_list_leaves_them_alone() {
    let (pools, _) = configured_writable_pools(1, 4, |_, _, drive| {
        *drive.walk_failures.lock() = std::collections::VecDeque::from_iter([StorageError::DiskAccessDenied]);
    });
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, V_FRESH, long_ago(), true)).await;

    sweep_purged_markers(&Ctx::background(), &pools).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.is_some(), "a listing the drives refuse stops the pass for this bucket, it reclaims nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_that_cannot_write_the_confirmation_back_loses_the_record_it_had_and_its_lock() {
    let path = purge_record_path(WRITABLE_BUCKET, RECORDED, V_FRESH);
    let refused = path.clone();
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.object_write_failure = Some((refused.clone(), StorageError::DiskFull));
    });

    verify_purged(&Ctx::background(), &pools, WRITABLE_BUCKET, &path, record_of(RECORDED, V_FRESH, unix_nanos(), false)).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.is_none(), "the confirmation could not be written, so no record appeared");
    let lock = pools.new_object_ns_lock(WRITABLE_BUCKET, RECORDED);
    let taken = lock.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await;
    assert!(taken.is_ok(), "the verification released the lock of the name even though its write failed");
    if let Ok(context) = taken {
        lock.unlock_exclusive(context);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_barrier_writes_no_record_when_the_node_cannot_read_the_metadata_of_the_bucket() {
    let unreadable = format!("{BUCKET_META_PREFIX}/{UNREADABLE_BUCKET}/.metadata.bin");
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.raw_read_failure = Some((unreadable.clone(), StorageError::FileCorrupt));
    });
    let error = refused_ok(get_replication_config(&pools.deps.buckets, &Ctx::background(), UNREADABLE_BUCKET).await);
    assert!(!s3lite_errkit::has(&error, &ConfigError::NotFound), "the node does not answer that the bucket carries no replication set; it cannot read the bucket at all: {error:#}");

    pools.write_purge_record(&Ctx::background(), UNREADABLE_BUCKET, RECORDED, (V_FRESH, true)).await;

    assert!(stored_record(&pools, UNREADABLE_BUCKET, RECORDED, V_FRESH).await.is_none(), "a purge whose bucket cannot be judged leaves no record: the purge itself is already committed");
}

// --------------------------------------------------------------------------- what the sweeper cannot reach

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_purge_whose_record_the_drives_refuse_is_committed_and_its_barrier_is_lost() {
    let record = purge_record_path(WRITABLE_BUCKET, RECORDED, V_BARRIER);
    let refused = record.clone();
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.object_write_failure = Some((refused.clone(), StorageError::DiskFull));
    });

    // the marker of the peer is written: only the record that is to remember its purge is refused
    let made = pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, RECORDED, creation(V_BARRIER)).await.expect("the creation of a marker no record has seen is made");
    assert!(made.delete_marker && made.version_id == V_BARRIER, "the marker the peer sends is written: {made:?}");

    let removed = purge(&pools, WRITABLE_BUCKET, RECORDED, V_BARRIER, true).await.expect("the purge is committed even though its record cannot be written");
    assert!(removed.delete_marker, "the version the purge removed is the marker: {removed:?}");
    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_BARRIER).await.is_none(), "a record the drives refuse is not retried and rolls no purge back");

    let late = pools.delete_object_with_barrier(&Ctx::background(), WRITABLE_BUCKET, RECORDED, creation(V_BARRIER)).await.expect("the late creation is answered; there is simply no barrier left to refuse it");
    assert!(late.delete_marker && late.version_id == V_BARRIER, "without the record the creation that arrives late is made again: {late:?}");
    let listed = versions_of(&pools, RECORDED).await;
    assert_eq!(listed.len(), 1, "the marker the lost barrier could not refuse is back on the drives: {listed:?}");
    assert_eq!((listed[0].version_id.as_str(), listed[0].delete_marker), (V_BARRIER, true), "and it is the very version the purge removed: {listed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_leaves_a_record_alone_that_the_drives_can_no_longer_answer_for() {
    let (pools, drives) = writable_pools(1, 4);
    let written = record_of(RECORDED, V_FRESH, long_ago(), true);
    store_record(&pools, WRITABLE_BUCKET, &written).await;

    // the listing names the record; by the time the sweeper reads it, every drive answers that no version of the name is there
    let gone = purge_record_path(WRITABLE_BUCKET, RECORDED, V_FRESH);
    for drive in drives.iter() {
        *drive.initial_raw_versions.lock() = Some((gone.clone(), Vec::new()));
    }

    sweep_purged_markers(&Ctx::background(), &pools).await;

    let left = stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.expect("the record is on the drives again as soon as the drives are asked once more");
    assert_eq!(left, written, "a confirmed record past its retention is reclaimed only by a pass that could read what it reclaims: {left:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_stops_taking_the_next_bucket_when_the_request_ends_in_the_middle_of_the_first_one() {
    let (arrived_tx, mut arrived) = tokio::sync::watch::channel(false);
    let (open_tx, _open) = tokio::sync::watch::channel(false);
    let (arrived_gate, open_gate) = (std::sync::Arc::new(arrived_tx), std::sync::Arc::new(open_tx));
    let opener = open_gate.clone();
    let (pools, _) = configured_writable_pools(1, 4, move |_, _, drive| {
        drive.listing_wait = Some((arrived_gate.clone(), open_gate.clone()));
    });
    pools.make_bucket(&Ctx::background(), OTHER_BUCKET, MakeBucketOptions::default()).await.expect("a second bucket of the node, so that the sweep has one more bucket to take");
    store_record(&pools, WRITABLE_BUCKET, &record_of(RECORDED, V_FRESH, long_ago(), true)).await;
    store_record(&pools, OTHER_BUCKET, &record_of(RECORDED, V_OLD, long_ago(), true)).await;

    let sweeping = Ctx::background();
    let ending = sweeping.clone();
    tokio::spawn(async move {
        let _ = arrived.changed().await;
        ending.cancel();
        let _ = opener.send(true);
    });

    sweep_purged_markers(&sweeping, &pools).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, RECORDED, V_FRESH).await.is_some(), "the request ended while the records of the first bucket were listed, so not one of them was read");
    assert!(stored_record(&pools, OTHER_BUCKET, RECORDED, V_OLD).await.is_some(), "a pass whose request ended does not start the buckets that come after the one it was in");
}

/// One version id for every record of the paginated sweep: the records differ only by their name, which is what the page marker moves past.
const V_PAGE: &str = "77777777-7777-4777-8777-777777777771";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sweep_of_a_bucket_whose_records_do_not_fit_one_page_reads_the_page_after_it() {
    let (pools, _) = writable_pools(1, 4);
    // one record more than a listing page answers, so that the sweeper has to ask for the page after the first one
    let mut names: Vec<String> = (0..=MAX_OBJECT_LIST).map(|index| format!("album/page-{index:05}.jpg")).collect();
    names.sort_by_key(|name| purge_record_path(WRITABLE_BUCKET, name, V_PAGE));
    let (last, rest) = names.split_last().expect("more than one record");
    store_record(&pools, WRITABLE_BUCKET, &record_of(last, V_PAGE, long_ago(), true)).await;
    for name in rest.iter() {
        store_record(&pools, WRITABLE_BUCKET, &record_of(name, V_PAGE, unix_nanos(), true)).await;
    }

    sweep_purged_markers(&Ctx::background(), &pools).await;

    assert!(stored_record(&pools, WRITABLE_BUCKET, last, V_PAGE).await.is_none(), "the record that waits beyond the first page is reclaimed by the same pass: it is the last name of the second page");
    assert!(stored_record(&pools, WRITABLE_BUCKET, &names[0], V_PAGE).await.is_some(), "a confirmed record inside its retention still rejects a late creation");
}

/// The refusal of a read that had to answer a document, taken out of the answer without asking it to be printable.
fn refused_ok<T>(answer: Result<T>) -> Error {
    match answer {
        Ok(_) => panic!("the read answered although it had to be refused"),
        Err(error) => error,
    }
}