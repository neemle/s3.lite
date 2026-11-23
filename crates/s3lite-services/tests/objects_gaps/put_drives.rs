//! A put over drives that fail or are gone: the parity it raises for the drives that are offline, the quorum it needs, the
//! incomplete bodies and the heal of what the drives missed.
use crate::bed::{heal_queue, is_a};
use crate::drive_set::DriveSet;
use s3lite_config::internal::config;
use s3lite_config::internal::config::drive;
use s3lite_ctx::Ctx;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketConfigUpdates, BucketMetadataStore, ObjectIO};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration, ReplicationStatsUpdates};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::readers::new_put_obj_reader;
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
use crate::support::reader_of;
use s3lite_services::internal::hash;
use std::sync::Arc;

const BUCKET: &str = "bkt";

/// The storage class of the server gives the objects fewer parity drives than half of the drives.
fn standard_parity(set: &DriveSet, parity: i32) {
    let storage_class = &set.server.app.cells.cfg.storage_class;
    let mut config = storage_class.read().clone();
    config.standard.parity = parity;
    storage_class.write().update(config);
}

fn pattern(length: usize) -> Vec<u8> {
    (0..length).map(|index| (index * 7 % 251) as u8).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_put_that_cannot_close_the_shards_of_enough_drives_fails_and_leaves_no_object() {
    let set = DriveSet::start("pd-close").await;
    // larger than a shard that travels inside the metadata: the shards are files that the drives take in streams
    let body = pattern(600_000);
    for drive in 0..3 {
        set.drives[drive].fail_create_file_after_reading(|| StorageError::FaultyDisk);
    }

    let _failed = set.put(BUCKET, "big", &body).await.expect_err("three of four drives did not keep their shard");

    for drive in &set.drives {
        drive.clear();
    }
    assert!(set.set.get_object_info(BUCKET, "big", ObjectOptions::default()).await.is_err(), "nothing was committed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_that_ends_before_its_declared_size_is_an_incomplete_body_and_leaves_no_object() {
    let set = DriveSet::start("pd-short").await;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(pattern(10)))));
    let reader = hash::new_reader(&Ctx::background(), source, hash::Options { size: 100, actual_size: 100, ..Default::default() }).expect("reader");

    let failed = set.set.put_object(BUCKET, "short", &mut new_put_obj_reader(Arc::new(reader)), ObjectOptions::default()).await.expect_err("the client sent 10 of 100 bytes");

    assert!(is_a::<IncompleteBody>(&failed), "{failed:#}");
    assert!(set.set.get_object_info(BUCKET, "short", ObjectOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_put_with_drives_offline_raises_the_parity_and_queues_the_heal_and_fails_without_a_write_quorum() {
    let set = DriveSet::start("pd-offline").await;
    standard_parity(&set, 1);
    let low = set.set.clone();
    let queued = heal_queue(&set.server.app.heal);

    let healthy = low.put_object(BUCKET, "healthy", &mut reader_of(&pattern(5000)), ObjectOptions::default()).await.expect("put");
    assert_eq!(healthy.parity_blocks, 1, "the parity of the set");
    assert!(queued.lock().is_empty(), "every drive took the object");

    set.drives[0].go_offline();
    let degraded = low.put_object(BUCKET, "degraded", &mut reader_of(&pattern(5000)), ObjectOptions::default()).await.expect("put");
    assert_eq!(degraded.parity_blocks, 2, "a drive is offline: one more parity drive keeps the guarantee");
    assert!(queued.lock().iter().any(|operation| operation.object == "degraded"), "the offline drive is queued for the heal of the object");
    assert_eq!(set.read(BUCKET, "degraded").await.expect("read"), pattern(5000));

    // a storage class that optimizes for capacity keeps its parity whatever the drives do
    let mut capacity = set.server.app.cells.cfg.storage_class.read().clone();
    capacity.optimize = "capacity".to_string();
    set.server.app.cells.cfg.storage_class.write().update(capacity);
    let kept = low.put_object(BUCKET, "kept", &mut reader_of(&pattern(5000)), ObjectOptions::default()).await.expect("put");
    assert_eq!(kept.parity_blocks, 1, "the parity of the storage class, with a drive offline");
    let mut availability = set.server.app.cells.cfg.storage_class.read().clone();
    availability.optimize = "availability".to_string();
    set.server.app.cells.cfg.storage_class.write().update(availability);

    set.drives[1].go_offline();
    let refused = low.put_object(BUCKET, "refused", &mut reader_of(&pattern(5000)), ObjectOptions::default()).await.expect_err("half of the drives are offline");
    assert!(is_a::<InsufficientWriteQuorum>(&refused), "{refused:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_put_of_a_speed_test_object_does_not_queue_a_heal() {
    let set = DriveSet::start("pd-speedtest").await;
    let queued = heal_queue(&set.server.app.heal);
    set.drives[0].go_offline();

    set.set.put_object(BUCKET, "speed", &mut reader_of(&pattern(5000)), ObjectOptions { speedtest: true, ..Default::default() }).await.expect("put");
    assert!(queued.lock().is_empty(), "a speed test object is not worth a heal");

    set.set.put_object(BUCKET, "real", &mut reader_of(&pattern(5000)), ObjectOptions::default()).await.expect("put");
    assert_eq!(queued.lock().len(), 1, "an object of a client is");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_put_whose_staged_object_is_gone_from_every_drive_is_an_incomplete_body() {
    let set = DriveSet::start("pd-gone").await;
    for drive in &set.drives {
        drive.fail("rename_data", || StorageError::FileNotFound);
    }

    let failed = set.put(BUCKET, "o", &pattern(5000)).await.expect_err("nothing to move into place");

    assert!(is_a::<IncompleteBody>(&failed), "the stream of the client ended before the object was staged: {failed:#}");
    for drive in &set.drives {
        drive.clear();
    }
    assert!(set.set.get_object_info(BUCKET, "o", ObjectOptions::default()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_with_a_size_below_minus_one_is_refused_before_anything_is_written() {
    let set = DriveSet::start("pd-size").await;
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(pattern(10)))));
    let reader = hash::new_reader(&Ctx::background(), source, hash::Options { size: -2, actual_size: -2, ..Default::default() });
    let Ok(reader) = reader else {
        // a reader of such a size cannot even be made: the put never sees it
        return;
    };

    let refused = set.set.put_object(BUCKET, "o", &mut new_put_obj_reader(Arc::new(reader)), ObjectOptions::default()).await.expect_err("an impossible size");

    assert!(!is_a::<IncompleteBody>(&refused), "the size is refused as an argument, not as a short body: {refused:#}");
    assert!(set.set.get_object_info(BUCKET, "o", ObjectOptions::default()).await.is_err());
}
