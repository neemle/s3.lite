//! More of the heal of a replaced drive: a pool that is one of several fails to heal, an object only one drive knows, a heal
//! that is canceled midway, and a drive that cannot tell its state before the heal.
use crate::drive_heal::{drive_paths, endpoint_of, heal_drive, pools_of, save_tracker};
use s3lite_config::internal::config::drive;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_pool_admin::{AutoHealError, heal_fresh_disk};
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_service_core::cmd::{BucketConfigUpdates, BucketMetadataRegistry, ObjectIO, pools};
use s3lite_service_core::cmd::hub_ports::{ReplicationStatsUpdates, TierConfigEditing};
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
use crate::support::{BUCKET, metadata_of};
use s3lite_logger::internal::logger::LogSink;
use s3lite_ctx::Ctx;
use s3lite_testkit::drive_faults::{Op, Rule};
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_with_several_pools_retries_a_drive_whose_object_cannot_be_healed() {
    let (server, faults) = TestServer::start_faulty_pools("heal-gaps-pools-fail", 2).await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "pooled", &[4u8; 300_000]).await;
    let drives = drive_paths(&server);
    let holder = drives.iter().position(|drive| drive.join(BUCKET).join("pooled").join("xl.meta").exists()).expect("a drive holds the object");
    std::fs::remove_dir_all(drives[holder].join(BUCKET).join("pooled")).unwrap();
    save_tracker(&server, holder, "heal-gaps-pools-fail").await;
    faults.inject(Rule::failing(Op::RenameData, holder));

    let (outcome, _) = heal_drive(&server, holder).await;

    let failure = outcome.expect_err("the object was not healed");
    assert!(s3lite_errkit::has(&failure, &AutoHealError::RetryHealing), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_only_one_drive_knows_is_not_a_find_of_the_heal_of_another_drive() {
    let server = TestServer::start("heal-gaps-dangling").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "lonely", &[6u8; 300_000]).await;
    server.put_object(BUCKET, "kept", &[7u8; 300_000]).await;
    let drives = drive_paths(&server);
    for drive in [0, 2, 3] {
        std::fs::remove_dir_all(drives[drive].join(BUCKET).join("lonely")).unwrap();
    }
    server.app.heal.heal_config.write().update(s3lite_services::internal::config::heal::Config { drive_workers: 2, bitrot: "off".to_string(), ..Default::default() });
    save_tracker(&server, 0, "heal-gaps-dangling").await;

    let (outcome, tracker) = heal_drive(&server, 0).await;

    outcome.expect("the heal ends");
    let tracker = tracker.expect("the tracker of the drive");
    assert!(tracker.items_healed >= 1, "the object that has its copies is healed: {} healed", tracker.items_healed);
    assert!(drives[0].join(BUCKET).join("kept").join("xl.meta").exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_heal_that_is_canceled_while_it_writes_ends_with_the_cancellation_and_keeps_the_bucket_open() {
    let (server, faults) = TestServer::start_faulty("heal-gaps-cancel").await;
    server.make_bucket(BUCKET).await;
    for name in ["a", "b", "c"] {
        server.put_object(BUCKET, name, &[1u8; 300_000]).await;
        std::fs::remove_dir_all(drive_paths(&server)[0].join(BUCKET).join(name)).unwrap();
    }
    save_tracker(&server, 0, "heal-gaps-cancel").await;
    let ctx = Ctx::background().child();
    let canceller = ctx.clone();
    faults.inject(Rule::observing(
        Op::RenameData,
        0,
        Arc::new(move |_| {
            canceller.cancel();
            Box::pin(async {})
        }),
    ));
    let objects = server.objects();
    let pools = pools_of(&objects);

    let outcome = heal_fresh_disk(&ctx, pools, endpoint_of(&server, 0)).await;

    assert!(outcome.is_err(), "a canceled heal is not a finished one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_drive_that_cannot_tell_its_state_after_the_checks_cannot_be_healed() {
    let (server, faults) = TestServer::start_faulty("heal-gaps-info").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[6u8; 300_000]).await;
    let mut failures = Vec::new();
    for skip in 1..8 {
        save_tracker(&server, 0, "heal-gaps-info").await;
        faults.clear();
        faults.inject(Rule::failing(Op::DiskInfo, 0).after(skip));
        if let (Err(failure), _) = heal_drive(&server, 0).await {
            failures.push(failure.to_string());
        }
    }
    faults.clear();

    assert!(failures.iter().any(|failure| failure.contains("unable to get disk information before healing it")), "{failures:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_whose_configuration_cannot_be_read_is_left_for_the_next_try_of_the_heal() {
    let server = TestServer::start("heal-gaps-rules").await;
    server.make_bucket(BUCKET).await;
    server.put_object(BUCKET, "obj", &[1u8; 300_000]).await;
    let drives = drive_paths(&server);
    std::fs::remove_dir_all(drives[0].join(BUCKET).join("obj")).unwrap();
    // the configuration of the bucket is not in memory and damaged on every drive
    metadata_of(&server).remove_entries(&[BUCKET.to_string()]);
    let meta = server.app.cells.rt.sys_dirs().meta().to_string();
    for drive in &drives {
        std::fs::write(drive.join(&meta).join("buckets").join(BUCKET).join(".metadata.bin").join("xl.meta"), b"not a configuration").unwrap();
    }
    save_tracker(&server, 0, "heal-gaps-rules").await;

    let (outcome, _) = heal_drive(&server, 0).await;

    let failure = outcome.expect_err("the rules of the bucket cannot be loaded");
    assert!(failure.to_string().contains("corrupt"), "the caller gets the failure to load the rules: {failure:#}");
}
