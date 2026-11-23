//! The purge barrier of delete markers over a real object layer: which purges leave a record, how a late creation of the
//! purged marker is answered, and what the sweep of the scanner does with the records (confirm, keep, reclaim, leave).
use crate::env::records;
use s3lite_etcd::cmd::ConfigError;
use s3lite_pools::erasure_purge_records::{
    PURGE_RECORD_RETENTION, PurgeRecord, purge_record_path, sweep_purged_markers, unix_nanos,
};
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::{NetLocker, RWLocker};
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_service_core::cmd::{ObjectDeleter, pools, read_config, save_config};
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::misc::MAX_OBJECT_LIST;
use s3lite_types::reloc::usage_cache::LegacyUsageCache;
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
use super::fixture::TestServer;
use s3lite_ctx::Ctx;
use s3lite_services::prelude::Result;
use std::time::Duration;

const BUCKET: &str = "purged";
const OTHER_VERSION: &str = "22222222-2222-4222-8222-222222222222";
const DAY_NANOS: i64 = 24 * 3600 * 1_000_000_000;

async fn node(tag: &str) -> TestServer {
    let server = TestServer::start(tag).await;
    let options = MakeBucketOptions { versioning_enabled: true, ..Default::default() };
    server.objects().make_bucket(&Ctx::background(), BUCKET, options).await.expect("a versioned bucket");
    server
}

fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

/// An object with a delete marker on top of it: the version of the marker.
async fn marker_over_object(server: &TestServer, object: &str) -> String {
    server.put_object_with(BUCKET, object, b"payload", versioned()).await;
    server.delete_object(BUCKET, object, versioned()).await.expect("a delete marker").version_id
}

/// The delete of one version, as a client (not `received`) or a peer of the replication (`received`) makes it.
async fn purge(server: &TestServer, object: &str, version_id: &str, received: bool) -> Result<ObjectInfo> {
    server.delete_object(BUCKET, object, ObjectOptions { versioned: true, version_id: version_id.to_string(), replication_request: received, ..Default::default() }).await
}

async fn stored_record(server: &TestServer, object: &str, version_id: &str) -> Option<PurgeRecord> {
    let pools = server.pools();
    match read_config(&Ctx::background(), &*pools, &purge_record_path(BUCKET, object, version_id)).await {
        Ok(buffer) => Some(PurgeRecord::decode(&buffer).expect("a record that can be read")),
        Err(error) if s3lite_errkit::has(&error, &ConfigError::NotFound) => None,
        Err(error) => panic!("the record cannot be read: {error:#}"),
    }
}

async fn store_record(server: &TestServer, object: &str, record: &PurgeRecord) {
    let pools = server.pools();
    save_config(&Ctx::background(), &*pools, &purge_record_path(BUCKET, object, &record.version_id), &record.encode()).await.expect("a record is stored");
}

async fn sweep(server: &TestServer) {
    sweep_purged_markers(&Ctx::background(), &server.pools()).await;
}

fn copy_of(object: &str, version_id: &str, purged_at: i64, confirmed: bool) -> PurgeRecord {
    PurgeRecord { object: object.to_string(), version_id: version_id.to_string(), purged_at, confirmed }
}

// ----------------------------------------------------------------------------- the barrier

#[tokio::test(flavor = "multi_thread")]
async fn a_marker_that_a_peer_purged_leaves_a_record_and_the_late_creation_of_that_marker_is_answered_as_done() {
    let server = node("purge-barrier").await;
    let marker = marker_over_object(&server, "doc").await;

    let purged = purge(&server, "doc", &marker, true).await.expect("the purge");

    assert!(purged.delete_marker, "the purge removed a marker");
    let record = stored_record(&server, "doc", &marker).await.expect("the purge is remembered");
    assert_eq!((record.object.as_str(), record.version_id.as_str(), record.confirmed), ("doc", marker.as_str(), false));
    assert!(record.purged_at > 0 && record.purged_at <= unix_nanos());

    let creation = ObjectOptions { versioned: true, version_id: marker.clone(), delete_marker: true, replication_request: true, ..Default::default() };
    let answered = server.delete_object(BUCKET, "doc", creation).await.expect("the creation is answered as done");
    assert!(answered.delete_marker && answered.version_id == marker && answered.name == "doc", "the creation is answered with the identity of the marker");
    let latest = server.stat_object(BUCKET, "doc", ObjectOptions::default()).await.expect("the data version is the latest again");
    assert!(!latest.delete_marker, "the marker was not made again");
    assert_eq!(latest.size, 7);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_purge_that_nothing_can_bring_back_leaves_no_record_and_the_creation_of_another_marker_is_made() {
    let server = node("purge-barrier-none").await;

    // a client purges a marker of a bucket that is not replicated
    let marker = marker_over_object(&server, "client").await;
    purge(&server, "client", &marker, false).await.expect("the purge");
    assert!(stored_record(&server, "client", &marker).await.is_none(), "an unreplicated bucket pays nothing");

    // a peer purges a version of data: there is no marker to bring back
    let version = server.put_object_with(BUCKET, "data", b"payload", versioned()).await.version_id;
    let purged = purge(&server, "data", &version, true).await.expect("the purge of data");
    assert!(!purged.delete_marker);
    assert!(stored_record(&server, "data", &version).await.is_none());

    // a creation of a marker nobody purged is made
    let creation = ObjectOptions { versioned: true, version_id: OTHER_VERSION.to_string(), delete_marker: true, replication_request: true, ..Default::default() };
    let made = server.delete_object(BUCKET, "fresh", creation).await.expect("a marker is made");
    assert!(made.delete_marker && made.version_id == OTHER_VERSION, "the marker is made with the version it came with");
    assert!(stored_record(&server, "fresh", OTHER_VERSION).await.is_none(), "a creation is no purge");
}

// ----------------------------------------------------------------------------- the sweep

#[tokio::test(flavor = "multi_thread")]
async fn the_sweep_confirms_a_purge_that_no_drive_holds_any_more_and_then_only_keeps_it() {
    let server = node("purge-sweep-confirm").await;
    let marker = marker_over_object(&server, "doc").await;
    purge(&server, "doc", &marker, true).await.expect("the purge");
    let written = stored_record(&server, "doc", &marker).await.expect("a record");

    sweep(&server).await;

    let confirmed = stored_record(&server, "doc", &marker).await.expect("the record is kept");
    assert!(confirmed.confirmed, "every drive lacks the marker");
    assert_eq!(confirmed.purged_at, written.purged_at, "the time of the purge is the one that counts for the retention");
    sweep(&server).await;
    assert_eq!(stored_record(&server, "doc", &marker).await, Some(confirmed), "a confirmed record within its retention is left alone");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sweep_does_not_confirm_a_purge_while_a_drive_still_holds_the_marker() {
    let server = node("purge-sweep-residue").await;
    let marker = marker_over_object(&server, "doc").await;
    let residue_file = server.drive(0, 0, 3).join(BUCKET).join("doc").join("xl.meta");
    let with_marker = std::fs::read(&residue_file).expect("the metadata of the drive");
    purge(&server, "doc", &marker, true).await.expect("the purge");
    // the drive that was down for the purge comes back with the marker that the others have lost
    std::fs::write(&residue_file, &with_marker).expect("the copy of the marker is back");

    sweep(&server).await;
    assert_eq!(stored_record(&server, "doc", &marker).await.map(|record| record.confirmed), Some(false), "a copy of the marker is left");

    std::fs::remove_dir_all(residue_file.parent().expect("the directory of the object")).expect("the copy is removed");
    sweep(&server).await;
    assert_eq!(stored_record(&server, "doc", &marker).await.map(|record| record.confirmed), Some(true));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sweep_reclaims_a_confirmed_record_only_after_its_retention_and_leaves_one_it_cannot_read() {
    let server = node("purge-sweep-retention").await;
    let (old, recent, unconfirmed_old) = ("22222222-2222-4222-8222-222222222221", "22222222-2222-4222-8222-222222222223", "22222222-2222-4222-8222-222222222224");
    let retention = PURGE_RECORD_RETENTION.as_nanos() as i64;
    store_record(&server, "a", &copy_of("a", old, unix_nanos() - retention - DAY_NANOS, true)).await;
    store_record(&server, "b", &copy_of("b", recent, unix_nanos() - DAY_NANOS, true)).await;
    store_record(&server, "c", &copy_of("c", unconfirmed_old, unix_nanos() - retention - DAY_NANOS, false)).await;
    let damaged_path = purge_record_path(BUCKET, "d", OTHER_VERSION);
    save_config(&Ctx::background(), &*server.pools(), &damaged_path, b"not a record").await.expect("a damaged record");

    sweep(&server).await;

    assert!(stored_record(&server, "a", old).await.is_none(), "a confirmed record past its retention is reclaimed");
    assert!(stored_record(&server, "b", recent).await.is_some(), "a confirmed record within its retention stays");
    let unconfirmed = stored_record(&server, "c", unconfirmed_old).await.expect("an unconfirmed record is never reclaimed by time");
    assert!(unconfirmed.confirmed, "its marker is gone, so the sweep confirms it");
    assert_eq!(read_config(&Ctx::background(), &*server.pools(), &damaged_path).await.expect("the damaged record stays"), b"not a record");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sweep_of_a_canceled_request_or_of_an_object_that_is_locked_changes_no_record() {
    let server = node("purge-sweep-skipped").await;
    let marker = marker_over_object(&server, "doc").await;
    purge(&server, "doc", &marker, true).await.expect("the purge");
    let pools = server.pools();

    let canceled = Ctx::background();
    canceled.cancel();
    sweep_purged_markers(&canceled, &pools).await;
    assert_eq!(stored_record(&server, "doc", &marker).await.map(|record| record.confirmed), Some(false));

    // the object is locked by a writer: the sweep waits for the lock until its request is canceled
    let holder = pools.new_object_ns_lock(BUCKET, "doc");
    let held = holder.get_lock(&Ctx::background(), &pools.deps.operation_timeout).await.expect("the lock of the object");
    let ctx = Ctx::background();
    let sweeper = {
        let (pools, ctx) = (pools.clone(), ctx.clone());
        tokio::spawn(async move { sweep_purged_markers(&ctx, &pools).await })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!sweeper.is_finished(), "the sweep waits for the lock of the object");
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), sweeper).await.expect("the sweep ends with its request").expect("no panic");
    assert_eq!(stored_record(&server, "doc", &marker).await.map(|record| record.confirmed), Some(false));

    holder.unlock_exclusive(held);
    sweep(&server).await;
    assert_eq!(stored_record(&server, "doc", &marker).await.map(|record| record.confirmed), Some(true), "released, the object is verified");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_sweep_goes_through_every_page_of_the_records_of_a_bucket() {
    let server = node("purge-sweep-pages").await;
    let retention = PURGE_RECORD_RETENTION.as_nanos() as i64;
    let long_ago = unix_nanos() - retention - DAY_NANOS;
    // one more record than a page of the listing holds
    let records: Vec<(String, String)> = (0..=MAX_OBJECT_LIST).map(|number| (format!("object-{number}"), format!("00000000-0000-4000-8000-{number:012}"))).collect();
    for (object, version) in &records {
        store_record(&server, object, &copy_of(object, version, long_ago, true)).await;
    }

    sweep(&server).await;

    let mut left = Vec::new();
    for (object, version) in &records {
        if stored_record(&server, object, version).await.is_some() {
            left.push(object.clone());
        }
    }
    assert!(left.is_empty(), "records of the second page were not reclaimed: {left:?}");
}
