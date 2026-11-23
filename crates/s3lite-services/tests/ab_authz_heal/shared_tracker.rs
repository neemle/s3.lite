//! The healing tracker of a drive as the heal loop shares it: progress, buckets, and the writes to the drive that carry its
//! status to the admin API.
use s3lite_batch::batch_policy_port::BatchPolicySnapshotHandle;
use s3lite_heal::heal_ports::HealSlots;
use s3lite_ilm::ExpiryOp;
use s3lite_pools::{HealingTrackerPersist, SharedHealingTracker};
use s3lite_pools::erasure_server_pool::ErasureServerPools;
use s3lite_ports::cmd::healing_tracker::{HealingTracker, init_healing_tracker, load_healing_tracker};
use s3lite_ports::ports::iam::IAMStorageAPI;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_replication::bucket_replication::ReplicationWorkerOperation;
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{AppState, BucketConfigUpdates, BucketMetadataStore, get_storage_via_endpoint, pools};
use s3lite_service_core::cmd::hub_ports::{ReplicationStatsUpdates, TierConfigEditing};
use s3lite_sysio::disk;
use s3lite_types::cmd::endpoint;
use s3lite_types::reloc::iam::snapshot;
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
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;

async fn drive_tracker(server: &TestServer, heal_id: &str) -> (HealingTracker, Arc<dyn StorageAPI>) {
    let objects = server.objects();
    let pools = objects.as_any().downcast_ref::<ErasureServerPools>().expect("pools");
    let endpoint = server.app.cells.rt.endpoints.read()[0].endpoints[0].clone();
    let disk = get_storage_via_endpoint(&pools.deps.drives, &endpoint).expect("drive");
    (init_healing_tracker(disk.clone(), heal_id, pools.sys()), disk)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_shared_tracker_follows_the_progress_of_the_heal() {
    let server = TestServer::start("tracker-shared").await;
    let (tracker, disk) = drive_tracker(&server, "heal-id").await;
    let shared = SharedHealingTracker::new(tracker.clone(), server.app);
    assert!(shared.disk().is_some());
    assert_eq!(shared.disk_index(), tracker.disk_index);
    assert_eq!(shared.started(), tracker.started);
    assert!(shared.queued_buckets().is_empty());

    shared.set_bucket("alpha");
    shared.set_object("object");
    assert_eq!((shared.get_bucket().as_str(), shared.get_object().as_str()), ("alpha", "object"));
    shared.update_progress(true, false, 10);
    shared.update_progress(false, false, 5);
    shared.update_progress(false, true, 1);
    let snapshot = shared.snapshot();
    assert_eq!((snapshot.items_healed, snapshot.items_failed, snapshot.items_skipped), (1, 1, 1));
    assert!(!shared.is_healed("alpha"));
    shared.bucket_done("alpha");
    assert!(shared.is_healed("alpha"));
    shared.resume();
    assert!(shared.get_last_update() <= s3lite_time::Timestamp::now());
    let taken = shared.into_inner();
    assert_eq!(taken.heal_id, "heal-id");
    drop(disk);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn saving_the_tracker_writes_it_to_the_drive_and_publishes_its_status() {
    let server = TestServer::start("tracker-save").await;
    let (tracker, disk) = drive_tracker(&server, "heal-id").await;
    let ctx = Ctx::background();
    let shared = SharedHealingTracker::new(tracker, server.app);
    shared.save(&ctx).await.unwrap();
    shared.update(&ctx).await.unwrap();
    let objects = server.objects();
    let pools = objects.as_any().downcast_ref::<ErasureServerPools>().unwrap();
    let loaded = load_healing_tracker(&ctx, Some(disk), pools.sys()).await.unwrap();
    assert_eq!(loaded.heal_id, "heal-id");
    assert_eq!(server.app.heal.background_heal_state().get_local_healing_disks().len(), 1, "the status is published");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tracker_without_a_location_is_placed_in_the_pools_when_it_is_saved() {
    let server = TestServer::start("tracker-locate").await;
    let (mut tracker, _) = drive_tracker(&server, "heal-id").await;
    let expected = (tracker.pool_index, tracker.set_index, tracker.disk_index);
    (tracker.pool_index, tracker.set_index, tracker.disk_index) = (-1, -1, -1);
    tracker.save(server.app, &Ctx::background()).await.unwrap();
    assert_eq!((tracker.pool_index, tracker.set_index, tracker.disk_index), expected);

    // without an object layer there is nothing to ask: the location stays unknown
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let (mut lost, _) = drive_tracker(&server, "other-heal-id").await;
    (lost.pool_index, lost.set_index, lost.disk_index) = (-1, -1, -1);
    let (bytes, _) = lost.save_prepare(bare).unwrap();
    assert!(!bytes.is_empty());
    assert_eq!(lost.pool_index, -1);
}
