//! The heal of a replaced drive, object by object: the versions it skips, the lifecycle actions it schedules on the way, the
//! failures that make it retry, and the drives that cannot be healed at all.
use anyhow::Result;
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_config::internal::config::drive;
use s3lite_ilm::ExpiryOp;
use s3lite_kernel::domain::kernel::workers;
use s3lite_pool_admin::{AutoHealError, heal_fresh_disk};
use s3lite_pools::HealingTrackerPersist;
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::healing_tracker::{HealingTracker, init_healing_tracker, load_healing_tracker};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{BucketMetadataStore, ObjectIO, get_storage_via_endpoint, pools};
use s3lite_service_core::cmd::hub_ports::TierConfigEditing;
use s3lite_sysio::disk;
use s3lite_types::cmd::endpoint;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::reloc::ilm::LC_EVENT_SRC_HEAL;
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
use crate::support::{BUCKET, enable_versioning, put_at, set_lifecycle, take_over_workers};
use s3lite_logger::internal::logger::LogSink;
use s3lite_ctx::Ctx;
use s3lite_services::internal::bucket::lifecycle;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::TestServer;
use std::path::PathBuf;
use std::sync::Arc;

pub fn drive_paths(server: &TestServer) -> Vec<PathBuf> {
    let pools = server.app.cells.rt.endpoints.read();
    pools.iter().flat_map(|pool| pool.endpoints.iter().map(|endpoint| PathBuf::from(&endpoint.url.path))).collect()
}

pub fn endpoint_of(server: &TestServer, drive: usize) -> Endpoint {
    server.app.cells.rt.endpoints.read().iter().flat_map(|pool| pool.endpoints.iter().cloned()).nth(drive).expect("a drive")
}

pub fn pools_of(objects: &Arc<dyn ObjectLayer>) -> &ErasureServerPools {
    objects.as_any().downcast_ref::<ErasureServerPools>().expect("erasure server pools")
}

/// A tracker of the drive is saved, as the start of the healing of a replaced drive leaves it.
pub async fn save_tracker(server: &TestServer, drive: usize, heal_id: &str) {
    let objects = server.objects();
    let pools = pools_of(&objects);
    let disk = get_storage_via_endpoint(&pools.deps.drives, &endpoint_of(server, drive)).expect("drive");
    let mut tracker = init_healing_tracker(disk, heal_id, pools.sys());
    tracker.save(server.app, &Ctx::background()).await.expect("tracker");
}

/// Heals the drive, and returns the outcome with the tracker the heal left on the drive (none after a failure).
pub async fn heal_drive(server: &TestServer, drive: usize) -> (Result<()>, Option<HealingTracker>) {
    let objects = server.objects();
    let pools = pools_of(&objects);
    let endpoint = endpoint_of(server, drive);
    let disk = get_storage_via_endpoint(&pools.deps.drives, &endpoint).expect("drive");
    let outcome = heal_fresh_disk(&Ctx::background(), pools, endpoint).await;
    let tracker = load_healing_tracker(&Ctx::background(), Some(disk), pools.sys()).await.ok();
    (outcome, tracker)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_written_after_the_healing_began_is_skipped_and_an_older_one_is_healed() {
    let server = TestServer::start("heal-drive-skip").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "before", &[1u8; 300_000]).await;
    let lost = drive_paths(&server)[0].join(BUCKET).join("before");
    std::fs::remove_dir_all(&lost).unwrap();
    save_tracker(&server, 0, "heal-id-skip").await;
    server.put_object(BUCKET, "after", &[2u8; 300_000]).await;

    let (outcome, tracker) = heal_drive(&server, 0).await;

    outcome.expect("the heal");
    assert!(lost.join("xl.meta").exists(), "the object of before the start is healed");
    let tracker = tracker.expect("the tracker of the drive");
    assert!(tracker.finished);
    assert_eq!(tracker.items_skipped, 1, "the object written after the start is not healed");
    assert!(tracker.items_healed >= 1, "{} healed", tracker.items_healed);
    assert_eq!(tracker.items_failed, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_heal_schedules_the_expiry_of_the_versions_a_rule_expires_and_heals_them_all_the_same() {
    let server = TestServer::start("heal-drive-lifecycle").await;
    server.make_bucket(BUCKET).await;
    enable_versioning(&server, BUCKET).await;
    let first = put_at(&server, BUCKET, "doc", 20, &[1u8; 300_000]).await;
    let second = put_at(&server, BUCKET, "doc", 15, &[2u8; 300_000]).await;
    put_at(&server, BUCKET, "young", 0, &[3u8; 300_000]).await;
    set_lifecycle(&server, BUCKET, "<Rule><ID>noncurrent</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays></NoncurrentVersionExpiration></Rule>").await;
    let drives = drive_paths(&server);
    let lost = [drives[0].join(BUCKET).join("doc"), drives[0].join(BUCKET).join("young")];
    for directory in &lost {
        std::fs::remove_dir_all(directory).unwrap();
    }
    save_tracker(&server, 0, "heal-id-lifecycle").await;
    let mut workers = take_over_workers(&server);

    let (outcome, _) = heal_drive(&server, 0).await;

    outcome.expect("the heal");
    assert!(lost.iter().all(|directory| directory.join("xl.meta").exists()), "an expired version is healed too: the expiry is decided again under the object lock");
    let queued = workers.expiry();
    assert_eq!(queued.expired(), std::collections::BTreeSet::from([("doc".to_string(), first.version_id.clone(), lifecycle::DELETE_VERSION_ACTION.0 as i32)]));
    assert!(queued.expire.iter().all(|task| task.src == LC_EVENT_SRC_HEAL));
    assert!(second.version_id != first.version_id);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_of_a_node_with_several_pools_heals_through_the_pool_that_holds_the_object() {
    let server = TestServer::start_pools("heal-drive-pools", 2).await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "pooled", &[4u8; 300_000]).await;
    let drives = drive_paths(&server);
    let holder = drives.iter().position(|drive| drive.join(BUCKET).join("pooled").join("xl.meta").exists()).expect("a drive holds the object");
    let lost = drives[holder].join(BUCKET).join("pooled");
    std::fs::remove_dir_all(&lost).unwrap();
    save_tracker(&server, holder, "heal-id-pools").await;

    let (outcome, tracker) = heal_drive(&server, holder).await;

    outcome.expect("the heal");
    assert!(lost.join("xl.meta").exists());
    assert!(tracker.expect("tracker").items_healed >= 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_cannot_take_the_healed_data_makes_the_heal_retry() {
    let (server, faults) = TestServer::start_faulty("heal-drive-failing").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[5u8; 300_000]).await;
    let lost = drive_paths(&server)[0].join(BUCKET).join("obj");
    std::fs::remove_dir_all(&lost).unwrap();
    faults.inject(Rule::failing(Op::RenameData, 0));
    save_tracker(&server, 0, "heal-id-failing").await;

    let (outcome, _) = heal_drive(&server, 0).await;

    let failure = outcome.expect_err("the object was not healed");
    assert!(s3lite_errkit::has(&failure, &AutoHealError::RetryHealing), "{failure:#}");
    assert!(!lost.join("xl.meta").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_with_too_few_drives_to_list_cannot_heal_a_drive() {
    let (server, faults) = TestServer::start_faulty("heal-drive-few").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[6u8; 300_000]).await;
    save_tracker(&server, 0, "heal-id-few").await;
    for drive in 1..4 {
        faults.inject(Rule::failing(Op::DiskInfo, drive));
    }

    let (outcome, _) = heal_drive(&server, 0).await;

    let failure = outcome.expect_err("the listing has one drive of four");
    assert!(failure.to_string().contains("not enough drives"), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_set_whose_drives_are_all_healing_is_ended_as_successful() {
    let server = TestServer::start("heal-drive-all").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[6u8; 300_000]).await;
    for drive in 0..4 {
        save_tracker(&server, drive, "heal-id-all").await;
    }

    let (outcome, _) = heal_drive(&server, 0).await;

    outcome.expect("nothing is left to list the objects of: the healing ends");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tracker_without_a_start_time_heals_every_version_there_is() {
    let server = TestServer::start("heal-drive-no-start").await;
    server.make_bucket(BUCKET).await;
    let objects = server.objects();
    let pools = pools_of(&objects);
    let disk = get_storage_via_endpoint(&pools.deps.drives, &endpoint_of(&server, 0)).expect("drive");
    let mut tracker = init_healing_tracker(disk, "heal-id-no-start", pools.sys());
    tracker.started = s3lite_time::Timestamp::default();
    tracker.save(server.app, &Ctx::background()).await.expect("tracker");
    // written after the tracker: with a start time it would be skipped
    server.put_object(BUCKET, "after", &[2u8; 300_000]).await;

    let (outcome, tracker) = heal_drive(&server, 0).await;

    outcome.expect("the heal");
    let tracker = tracker.expect("the tracker of the drive");
    assert_eq!(tracker.items_skipped, 0);
    assert!(tracker.items_healed >= 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_the_tracker_has_healed_already_is_not_healed_again() {
    let server = TestServer::start("heal-drive-healed-bucket").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[1u8; 300_000]).await;
    let lost = drive_paths(&server)[0].join(BUCKET).join("obj");
    std::fs::remove_dir_all(&lost).unwrap();
    let objects = server.objects();
    let pools = pools_of(&objects);
    let disk = get_storage_via_endpoint(&pools.deps.drives, &endpoint_of(&server, 0)).expect("drive");
    let mut tracker = init_healing_tracker(disk, "heal-id-healed-bucket", pools.sys());
    tracker.healed_buckets.push(BUCKET.to_string());
    tracker.save(server.app, &Ctx::background()).await.expect("tracker");

    let (outcome, _) = heal_drive(&server, 0).await;

    outcome.expect("the heal ends: the bucket needs nothing");
    assert!(!lost.exists(), "the objects of a bucket that is healed already are not looked at");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_whose_metadata_cannot_be_read_on_any_drive_is_healed_as_a_whole_and_reported() {
    let server = TestServer::start("heal-drive-unreadable").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[1u8; 300_000]).await;
    for drive in drive_paths(&server) {
        std::fs::write(drive.join(BUCKET).join("obj").join("xl.meta"), b"not metadata").unwrap();
    }
    save_tracker(&server, 0, "heal-id-unreadable").await;

    let (outcome, _) = heal_drive(&server, 0).await;

    let failure = outcome.expect_err("nothing could be healed");
    assert!(s3lite_errkit::has(&failure, &AutoHealError::RetryHealing), "{failure:#}");
}
