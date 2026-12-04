use super::*;
use crate::{
    DecomBucketInfo, ObjectLayerDeps, PoolDecommissionInfo, StorageError,
    pool_admin_test_support::{
        EXPIRE_ALL_ARCHIVE_VERSIONS, EXPIRE_ARCHIVE, MOVING_BUCKET, MOVING_OBJECT, TIERED_ID, TIERED_OBJECT,
        assert_expired_from_pools, assert_marker_moved, assert_object_moved, configured_memory_pools, drive::TestDrive,
        enable_versioning, in_memory_pools, listing_of_removed_tiered_version, listing_of_removed_version,
        offline_pools, pools_with_drives, record_notifications, remove_versions_after_listing, set_lifecycle,
        write_damaged_archive_metadata, write_expired_restore, write_marker, write_moving_object,
        write_moving_object_at, write_moving_revision, write_tiered_object, write_tiered_revision,
    },
};
use s3lite_ctx::Ctx;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_time::Timestamp;
use s3lite_types::cmd::VolInfo;
use std::sync::Arc;

fn photos() -> DecomBucketInfo {
    DecomBucketInfo {
        name: "photos".into(),
        ..Default::default()
    }
}

#[test]
fn a_decommission_returns_its_first_failed_bucket() {
    let ctx = Ctx::background();
    let mut first = super::first_failure::FirstFailure::default();
    first.record(&ctx, &photos(), StorageError::FileAccessDenied.into());
    let videos = DecomBucketInfo {
        name: "videos".into(),
        ..Default::default()
    };
    first.record(&ctx, &videos, StorageError::FaultyDisk.into());
    assert_eq!(
        first.0.unwrap().downcast_ref::<StorageError>(),
        Some(&StorageError::FileAccessDenied)
    );
}

#[tokio::test]
async fn one_corrupt_physical_header_prevents_an_empty_bucket_verdict() {
    let mut bad = TestDrive::new("/data/pool-0/disk-0");
    bad.corrupt_object_metadata
        .push(("photos".into(), "archive/old/image.jpg".into()));
    let bad = Arc::new(bad) as Arc<dyn StorageAPI>;
    let good = Arc::new(TestDrive::new("/data/pool-0/disk-1")) as Arc<dyn StorageAPI>;
    let peers = vec![Some(bad), Some(good), None, None];
    let pools = pools_with_drives(ObjectLayerDeps::standalone(), vec![peers]);
    let ctx = Ctx::background();

    let failure = pools.check_after_decom_bucket(&ctx, 0, &photos()).await.unwrap_err();
    assert!(failure.to_string().contains("archive/old/image.jpg/xl.meta"));
    assert!(failure.to_string().contains("photos"));
}

#[tokio::test]
async fn a_pool_without_enough_live_drives_cannot_confirm_decommission() {
    let mut removed = TestDrive::new("/data/pool-0/disk-0");
    removed.failure = Some(StorageError::DiskNotFound);
    let slots = vec![Some(Arc::new(removed) as Arc<dyn StorageAPI>), None, None, None];
    let pools = pools_with_drives(ObjectLayerDeps::standalone(), vec![slots]);
    let ctx = Ctx::background().child();

    let failure = pools.check_after_decom_bucket(&ctx, 0, &photos()).await.unwrap_err();
    assert!(crate::is_err_read_quorum(&failure), "{failure:#}");
    ctx.cancel();
    let failure = pools.check_after_decom_bucket(&ctx, 0, &photos()).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&failure));
}

#[tokio::test]
async fn a_set_with_no_online_drives_cannot_produce_an_empty_namespace_listing() {
    use crate::ErasureObjectsErasureServerPoolRebalance1;

    let pools = offline_pools(2);
    let ctx = Ctx::background();
    let set = &pools.server_pools[0].sets[0];
    let unexpected_entry: crate::MetaCacheEntryCallback = Arc::new(|_| panic!("no drive can list entries"));
    let decommission = set
        .list_objects_to_decommission(&ctx, &photos(), unexpected_entry.clone())
        .await
        .unwrap_err();
    let rebalance = set
        .list_objects_to_rebalance(&ctx, MOVING_BUCKET, unexpected_entry)
        .await
        .unwrap_err();
    for failure in [decommission, rebalance] {
        assert!(failure.to_string().contains("no online drives"), "{failure:#}");
        assert!(failure.to_string().contains("/pool-0/"), "{failure:#}");
    }
}

#[tokio::test]
async fn a_decommission_request_rejects_an_invalid_pool_index_and_single_pool() {
    let pools = in_memory_pools(1, &[]);
    let ctx = Ctx::background();
    for index in [-1, 1] {
        let error = pools.get_decommission_pool_space_info(index).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &crate::RequestError::InvalidArgument));
    }
    for indices in [&[][..], &[0][..]] {
        let error = pools.start_decommission(&ctx, indices).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &crate::RequestError::InvalidArgument));
    }
    for index in [-1, 0] {
        let error = pools.complete_decommission(&ctx, index).await.unwrap_err();
        assert!(s3lite_errkit::has(&error, &crate::RequestError::InvalidArgument));
    }
    assert!(!pools.engine().is_decommission_running());
}

#[tokio::test]
async fn a_cancelled_decommission_does_not_start_a_bucket_walk() {
    let pools = offline_pools(2);
    let ctx = Ctx::background().child();
    ctx.cancel();
    let source = &pools.server_pools[0];
    let bucket = photos();

    let error = pools.decommission_pool(&ctx, 0, source, &bucket).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));
    let error = pools
        .decommission_pool_walk(&ctx, 0, source, &bucket)
        .await
        .unwrap_err();
    assert!(s3lite_ctx::is_canceled(&error));
}

#[tokio::test]
async fn a_decommission_walk_can_be_cancelled_after_it_is_prepared() {
    use super::pool_walk::PoolWalk;

    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background().child();
    let source = &pools.server_pools[0];
    let walk = Arc::new(
        PoolWalk::new(pools.clone(), ctx.clone(), 0, source, &photos())
            .await
            .unwrap(),
    );
    ctx.cancel();

    let error = walk.run(source).await.unwrap_err();

    assert!(s3lite_ctx::is_canceled(&error));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn migration_reports_cancellation_during_the_disk_probe_before_listing() {
    use crate::ErasureServerPoolsPoolRebalance2;

    for decommission in [true, false] {
        let started = Arc::new(tokio::sync::Notify::new());
        let resume = Arc::new(tokio::sync::Notify::new());
        let pools = configured_memory_pools(
            2,
            &[VolInfo {
                name: MOVING_BUCKET.into(),
                ..Default::default()
            }],
            |pool, index, drive| {
                if pool == 0 && index == 0 {
                    drive.disk_probe_wait = Some((started.clone(), resume.clone()));
                }
            },
        );
        let ctx = Ctx::background().child();
        let move_bucket = async {
            if decommission {
                pools
                    .decommission_pool_walk(&ctx, 0, &pools.server_pools[0], &photos())
                    .await
                    .map(|_| ())
            } else {
                pools.rebalance_bucket(&ctx, MOVING_BUCKET, 0).await
            }
        };
        let cancel = async {
            started.notified().await;
            ctx.cancel();
            resume.notify_one();
        };

        let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            tokio::join!(move_bucket, cancel)
        })
        .await
        .unwrap();
        assert!(s3lite_ctx::is_canceled(&result.unwrap_err()));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_during_a_decommission_listing_keeps_the_bucket_pending() {
    let started = Arc::new(tokio::sync::Notify::new());
    let resume = Arc::new(tokio::sync::Notify::new());
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, drive| {
            if pool == 0 && index == 0 {
                drive.listing_wait = Some((started.clone(), resume.clone()));
            }
        },
    );
    let ctx = Ctx::background().child();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    let bucket = photos();
    pools.pool_meta.write().queue_buckets(0, std::slice::from_ref(&bucket));
    let cancel_listing = async {
        started.notified().await;
        ctx.cancel();
        resume.notify_one();
    };

    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        tokio::join!(pools.decommission_in_background(&ctx, 0), cancel_listing)
    })
    .await
    .unwrap();
    assert!(s3lite_ctx::is_canceled(&result.unwrap_err()));
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
}

#[tokio::test]
async fn decommission_cannot_start_or_verify_when_the_bucket_list_is_unavailable() {
    let pools = configured_memory_pools(2, &[], |_, _, disk| {
        disk.volume_listing_failure = Some(StorageError::DiskAccessDenied);
    });
    let ctx = Ctx::background();

    let start = pools.decommission_pools(&ctx, &[0]).await.unwrap_err();
    let verify = pools.check_after_decom(&ctx, 0).await.unwrap_err();
    assert!(s3lite_errkit::has(&start, &crate::ErasureError::ReadQuorum), "{start:#}");
    assert!(s3lite_errkit::has(&verify, &crate::ErasureError::ReadQuorum), "{verify:#}");
    assert!(!pools.pool_meta.read().is_suspended(0));
    assert!(pools.pool_meta.read().pending_buckets(0).is_empty());
}

#[tokio::test]
async fn decommission_verification_checks_the_user_buckets_after_the_system_buckets() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo { name: MOVING_BUCKET.into(), ..Default::default() }],
        |pool, disk, drive| {
            if pool == 0 && disk == 0 {
                drive.corrupt_object_metadata.push((MOVING_BUCKET.into(), MOVING_OBJECT.into()));
            }
        },
    );

    let error = pools.check_after_decom(&Ctx::background(), 0).await.unwrap_err();
    assert!(error.to_string().contains(&format!("{MOVING_OBJECT}/xl.meta")), "{error:#}");
    assert!(error.to_string().contains(MOVING_BUCKET), "{error:#}");
}

#[tokio::test]
async fn a_decommission_rejects_an_unknown_pool_and_a_second_start_on_a_running_pool() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();

    let unknown = pools.start_decommission(&ctx, &[2]).await.unwrap_err();
    assert!(s3lite_errkit::has(&unknown, &crate::RequestError::InvalidArgument), "{unknown:#}");
    assert!(!pools.pool_meta.read().is_suspended(0));

    pools.start_decommission(&ctx, &[0]).await.unwrap();
    let pending = || pools.pool_meta.read().pending_buckets(0).iter().map(DecomBucketInfo::string).collect::<Vec<_>>();
    let original = pending();
    let running = pools.start_decommission(&ctx, &[0]).await.unwrap_err();
    assert!(
        s3lite_errkit::has(&running, &crate::PoolOpError::DecommissionAlreadyRunning),
        "{running:#}"
    );
    assert_eq!(pending(), original);
}

#[tokio::test]
async fn decommission_cancel_stops_the_worker_even_if_its_checkpoint_write_fails() {
    let pools = configured_memory_pools(2, &[], |_, _, disk| {
        disk.file_write_failure = Some(StorageError::DiskAccessDenied);
    });
    let ctx = Ctx::background();
    let worker = ctx.child();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.decommission_cancelers.lock()[0] = Some(worker.clone());

    pools.cancel_decommission(&ctx, 0).await.unwrap_err();
    assert!(worker.is_cancelled());
    assert!(pools.pool_meta.read().pools[0].decommission.as_ref().unwrap().canceled);
}

#[tokio::test]
async fn decommission_keeps_its_loaded_state_when_a_peer_checkpoint_is_corrupt() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    crate::save_config(&ctx, pools.server_pools[0].as_ref(), "pool.bin", b"truncated")
        .await
        .unwrap();

    pools.reload_decommission_meta(&ctx).await.unwrap_err();
    assert!(pools.pool_meta.read().is_suspended(0));
    assert!(!pools.pool_meta.read().is_suspended(1));
}

#[tokio::test]
async fn decommission_keeps_a_pending_bucket_whose_rules_are_still_loading() {
    let pools = in_memory_pools(
        2,
        &[VolInfo { name: MOVING_BUCKET.into(), ..Default::default() }],
    );
    let unavailable = crate::pool_admin_test_support::pools_with_bucket_metadata_loading();
    pools.deps.buckets.bucket_versioning_sys.svc_set(Some(Arc::new(
        s3lite_bucket_meta::new_bucket_versioning_sys_over(
            &unavailable.deps.buckets.bucket_metadata_sys,
            unavailable.deps.host,
        ),
    )));
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    let error = pools.decommission_in_background(&ctx, 0).await.unwrap_err();
    assert!(
        s3lite_errkit::has(&error, &crate::BucketMetadataError::BucketMetadataNotInitialized),
        "{error:#}"
    );
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_deleted_during_listing_does_not_strand_the_bucket() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, drive| {
            if pool == 0 {
                *drive.initial_walk_entries.get_mut() = Some(listing_of_removed_version(index));
            }
        },
    );
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    pools.decommission_in_background(&ctx, 0).await.unwrap();

    let meta = pools.pool_meta.read();
    assert!(meta.is_bucket_decommissioned(0, MOVING_BUCKET));
    assert_eq!(
        meta.pools[0].decommission.as_ref().unwrap().items_decommission_failed,
        0
    );
    drop(meta);
    assert_expired_from_pools(&pools, &ctx).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_does_not_resurrect_data_or_markers_removed_during_copy() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, drive| {
            if pool == 0 {
                remove_versions_after_listing(index, drive);
            }
        },
    );
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    pools.decommission_in_background(&ctx, 0).await.unwrap();

    assert_expired_from_pools(&pools, &ctx).await;
    let error = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, Default::default())
        .await
        .unwrap_err();
    assert!(crate::is_err_object_not_found(&error));
    let meta = pools.pool_meta.read();
    assert!(meta.is_bucket_decommissioned(0, MOVING_BUCKET));
    let stats = meta.pools[0].decommission.as_ref().unwrap();
    assert_eq!((stats.items_decommissioned, stats.items_decommission_failed), (0, 0));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bucket_with_undecodable_version_metadata_stays_queued() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    write_damaged_archive_metadata(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    let error = pools.decommission_in_background(&ctx, 0).await.unwrap_err();

    assert!(
        error.to_string().contains(&format!("{MOVING_OBJECT}/xl.meta")),
        "{error:#}"
    );
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
    let target = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await;
    assert!(matches!(target, Err(error) if crate::is_err_object_not_found(&error)));
}

#[tokio::test]
async fn a_directory_read_error_keeps_the_drive_from_confirming_it_is_empty() {
    let pools = offline_pools(1);
    let mut broken = TestDrive::new("/data/pool-0/disk-0");
    broken.failure = Some(StorageError::FaultyDisk);
    let disk = Arc::new(broken) as Arc<dyn StorageAPI>;
    let failure = pools
        .check_drive_empty(&Ctx::background(), &disk, &photos())
        .await
        .unwrap_err();
    assert_eq!(failure.downcast_ref::<StorageError>(), Some(&StorageError::FaultyDisk));
}

#[tokio::test]
async fn a_directory_read_that_finishes_after_cancellation_cannot_confirm_the_drive_is_empty() {
    let pools = offline_pools(2);
    let ctx = Ctx::background().child();
    let bucket = photos();
    let started = Arc::new(tokio::sync::Notify::new());
    let resume = Arc::new(tokio::sync::Notify::new());
    let mut disk = TestDrive::new("/data/listing-drive");
    disk.listing_wait = Some((started.clone(), resume.clone()));
    let disk: Arc<dyn StorageAPI> = Arc::new(disk);
    let cancel = async {
        started.notified().await;
        ctx.cancel();
        resume.notify_one();
    };

    let (result, ()) = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        tokio::join!(pools.check_drive_empty(&ctx, &disk, &bucket), cancel)
    })
    .await
    .unwrap();
    assert!(s3lite_ctx::is_canceled(&result.unwrap_err()));
    let after = pools.check_drive_empty(&ctx, &disk, &bucket).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&after));
}

#[test]
fn verification_skips_internal_usage_cache_but_detects_legacy_object_metadata() {
    let pools = offline_pools(1);
    let bucket = DecomBucketInfo {
        name: pools.sys().meta().into(),
        prefix: "buckets".into(),
    };
    let usage_directory = format!("{}/", crate::DATA_USAGE_CACHE_NAME);
    let mut pending = Vec::new();
    pools
        .check_entries_empty(
            &bucket,
            "buckets",
            &[usage_directory, "photos/".into(), "tmp.json".into()],
            &mut pending,
        )
        .unwrap();
    assert_eq!(pending, ["buckets/photos/"]);

    let error = pools
        .check_entries_empty(
            &bucket,
            &pending[0],
            &[crate::XL_STORAGE_FORMAT_FILE_V1.into()],
            &mut Vec::new(),
        )
        .unwrap_err();
    assert!(error.to_string().contains(crate::XL_STORAGE_FORMAT_FILE_V1));
}

#[tokio::test]
async fn decommission_queues_configuration_and_metadata_before_user_buckets() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: "photos".into(),
            ..Default::default()
        }],
    );
    let buckets: Vec<_> = pools
        .get_buckets_to_decommission(&Ctx::background())
        .await
        .unwrap()
        .iter()
        .map(DecomBucketInfo::string)
        .collect();
    assert_eq!(
        buckets,
        [
            format!("{}/{}", pools.sys().meta(), crate::SYS_CONFIG_PREFIX),
            format!("{}/{}", pools.sys().meta(), crate::BUCKET_META_PREFIX),
            "photos".into(),
        ]
    );
}

#[tokio::test]
async fn decommission_can_restart_when_its_metadata_volumes_already_exist() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();

    pools.prepare_decommission_buckets(&ctx, &[]).await.unwrap();
    pools.prepare_decommission_buckets(&ctx, &[]).await.unwrap();

    for pool in &pools.server_pools {
        for drive in pool.sets[0].get_disks().iter().flatten() {
            for system in [crate::SYS_CONFIG_PREFIX, crate::BUCKET_META_PREFIX] {
                let name = format!("{}/{system}", pools.sys().meta());
                assert_eq!(drive.stat_vol(&ctx, name.clone()).await.unwrap().name, name);
            }
        }
    }
}

#[tokio::test]
async fn decommission_does_not_queue_work_when_its_metadata_volume_cannot_be_created() {
    let pools = configured_memory_pools(2, &[], |_, _, drive| {
        drive.volume_creation_failure = Some(StorageError::DiskFull);
    });
    let ctx = Ctx::background();

    let error = pools.start_decommission(&ctx, &[0]).await.unwrap_err();

    assert!(
        s3lite_errkit::find::<_, crate::StorageFull>(&error).is_some(),
        "{error:#}"
    );
    assert!(!pools.decommission_is_running());
    assert!(pools.pool_meta.read().pools[0].decommission.is_none());
}

#[tokio::test]
async fn persisted_decommission_failure_without_a_worker_leaves_no_running_pool() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    assert!(pools.decommission_is_running());

    pools.decommission_failed(&ctx, 0).await.unwrap();
    pools.reload_decommission_meta(&ctx).await.unwrap();

    assert!(!pools.decommission_is_running());
    assert!(pools.pool_meta.read().pools[0].decommission.as_ref().unwrap().failed);
}

#[tokio::test]
async fn cancellation_is_persisted_and_stops_the_decommission_worker() {
    let pools = in_memory_pools(2, &[]);
    let ctx = Ctx::background();
    let worker = ctx.child();
    pools.pool_meta.write().pools[0].decommission = Some(PoolDecommissionInfo {
        start_time: Timestamp::now(),
        ..Default::default()
    });
    pools.decommission_cancelers.lock()[0] = Some(worker.clone());

    pools.cancel_decommission(&ctx, 0).await.unwrap();
    assert!(worker.is_cancelled());
    assert!(!pools.decommission_is_running());
    pools.cancel_decommission(&ctx, 0).await.unwrap();
    pools.pool_meta.write().pools[0].decommission = None;
    pools.engine().reload_pool_meta(&ctx).await.unwrap();
    assert!(pools.pool_meta.read().pools[0].decommission.as_ref().unwrap().canceled);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_decommission_of_an_empty_pool_completes_and_persists_its_final_status() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background().child();
    pools.engine().decommission(&ctx, &[0]).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while !pools.pool_meta.read().pools[0].decommission.as_ref().unwrap().complete {
            tokio::task::yield_now().await;
        }
        loop {
            let mut persisted = crate::PoolMeta::default();
            persisted
                .load(&ctx, pools.server_pools[0].as_ref(), &pools.server_pools)
                .await
                .unwrap();
            if persisted.pools[0].decommission.as_ref().unwrap().complete {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("empty pool should decommission");
    ctx.cancel();
    assert!(pools.pool_meta.read().pending_buckets(0).is_empty());
    pools.complete_decommission(&Ctx::background(), 0).await.unwrap();
}

#[tokio::test]
async fn a_decommission_trace_names_the_version_and_reports_its_failure() {
    let pools = offline_pools(2);
    let ctx = Ctx::background().child();
    let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
    pools
        .deps
        .tele
        .trace
        .subscribe(crate::admin_types::TRACE_DECOMMISSION, sender, ctx.to_token(), None)
        .unwrap();
    let failure = anyhow::Error::new(StorageError::FaultyDisk);
    let paths = [
        "photos".into(),
        "image.jpg".into(),
        "26dcf5b5-2c44-4208-ac8e-f6814b427947".into(),
    ];
    DecomMetrics {}.log(&pools.deps, crate::DECOM_METRIC_DECOMMISSION_OBJECT, 0, &paths)(20, Some(&failure));

    let trace = receiver.try_recv().unwrap();
    assert!(trace.func_name.contains("(pool-id=0)"));
    assert_eq!(trace.path, paths.join(" "));
    assert_eq!(trace.bytes, 20);
    assert_eq!(trace.error, failure.to_string());
    ctx.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_verifies_the_destination_before_retiring_the_source() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let bucket = photos();
    let original = write_moving_object(&pools, &ctx).await;
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ARCHIVE);
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, std::slice::from_ref(&bucket));

    tokio::time::timeout(
        std::time::Duration::from_secs(4),
        pools.decommission_in_background(&ctx, 0),
    )
    .await
    .unwrap()
    .unwrap();

    assert_object_moved(&pools, &original).await;
    assert!(pools.pool_meta.read().pending_buckets(0).is_empty());
    assert!(pools.pool_meta.read().is_bucket_decommissioned(0, MOVING_BUCKET));
    assert!(pools.decommission_bucket(&ctx, 0, &bucket).await.unwrap().is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_decommission_saves_the_key_after_the_checkpoint_interval() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    let previous = Timestamp::from_secs_nanos(1_700_000_000, 0);
    {
        let mut meta = pools.pool_meta.write();
        meta.decommission(0, space).unwrap();
        meta.pools[0].last_update = previous;
        meta.queue_buckets(0, &[photos()]);
    }

    assert_eq!(
        pools
            .decommission_pool_walk(&ctx, 0, &pools.server_pools[0], &photos())
            .await
            .unwrap(),
        1
    );

    let mut saved = crate::PoolMeta::default();
    saved
        .load(&ctx, pools.server_pools[0].as_ref(), &pools.server_pools)
        .await
        .unwrap();
    assert!(saved.pools[0].last_update > previous);
    assert_eq!(saved.pools[0].decommission.as_ref().unwrap().object, MOVING_OBJECT);
    assert_eq!(saved.pending_buckets(0).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_leaves_a_bucket_queued_when_the_source_cannot_be_retired() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, drive| {
            if pool == 0 {
                drive
                    .delete_failures
                    .get_mut()
                    .push_back(StorageError::DiskAccessDenied);
                if index == 0 {
                    drive.raw_read_failure = Some((MOVING_OBJECT.into(), StorageError::DiskAccessDenied));
                }
            }
        },
    );
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    let error = pools.decommission_in_background(&ctx, 0).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied), "{error:#}");

    for pool in &pools.server_pools {
        let options = crate::ObjectOptions {
            version_id: crate::migration_version_key(&original.version_id),
            ..Default::default()
        };
        let info = pool
            .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, options)
            .await
            .unwrap();
        assert_eq!(info.e_tag, original.e_tag);
    }
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_removes_a_stale_copy_without_overwriting_the_newer_destination() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let stale = write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_000_000, 0)).await;
    let winner = write_moving_revision(&pools, &ctx, 1, Timestamp::from_secs_nanos(1_700_000_001, 0)).await;
    assert_eq!(winner.version_id, stale.version_id);
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &photos())
        .await
        .unwrap();

    assert_object_moved(&pools, &winner).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_preserves_markers_and_moves_the_remote_object_reference() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    write_moving_object(&pools, &ctx).await;
    let marker = write_marker(&pools, &ctx).await;
    let tiered = write_tiered_object(&pools, &ctx).await;
    let bucket = photos();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &bucket)
        .await
        .unwrap();

    assert_marker_moved(&pools, &ctx, &marker).await;
    let options = crate::ObjectOptions {
        version_id: TIERED_ID.into(),
        ..Default::default()
    };
    let remote = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options.clone())
        .await
        .unwrap();
    assert_eq!(remote.transitioned_object.name, tiered.transitioned_obj_name);
    assert_eq!(remote.transitioned_object.version_id, tiered.transition_version_id);
    let failure = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_version_not_found(&failure), "{failure:#}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_destination_keeps_the_source_and_the_bucket_pending() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 1 {
                disk.object_write_failure = Some((MOVING_OBJECT.into(), StorageError::DiskFull));
            }
        },
    );
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    tokio::time::timeout(
        std::time::Duration::from_secs(4),
        pools.engine().restart_decommission(&ctx, 0),
    )
    .await
    .unwrap();
    let still_here = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, crate::ObjectOptions::default())
        .await
        .unwrap();
    assert_eq!(still_here.e_tag, original.e_tag);
    let metadata = pools.pool_meta.read();
    let state = metadata.pools[0].decommission.as_ref().unwrap();
    assert!(state.failed);
    assert_eq!(state.items_decommission_failed, 1);
    assert_eq!(metadata.pending_buckets(0).len(), 1);
    drop(metadata);
    assert!(pools.verify_decommission(&ctx, &ctx, 0).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_destination_that_cannot_write_a_tier_reference_leaves_it_in_the_source() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 1 {
                disk.object_write_failure = Some((TIERED_OBJECT.into(), StorageError::DiskFull));
            }
        },
    );
    let ctx = Ctx::background();
    let original = write_tiered_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    assert!(pools.decommission_in_background(&ctx, 0).await.is_err());

    let options = crate::ObjectOptions {
        version_id: TIERED_ID.into(),
        ..Default::default()
    };
    let retained = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options.clone())
        .await
        .unwrap();
    assert_eq!(retained.transitioned_object.name, original.transitioned_obj_name);
    let failure = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_version_not_found(&failure), "{failure:#}");
    let meta = pools.pool_meta.read();
    assert_eq!(meta.pending_buckets(0).len(), 1);
    assert_eq!(
        meta.pools[0].decommission.as_ref().unwrap().items_decommission_failed,
        1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_marker_copy_keeps_the_delete_marker_in_the_source() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 1 {
                disk.object_write_failure = Some((MOVING_OBJECT.into(), StorageError::DiskFull));
            }
        },
    );
    let ctx = Ctx::background();
    let marker = write_marker(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    assert!(pools.decommission_in_background(&ctx, 0).await.is_err());

    let options = crate::ObjectOptions {
        version_id: marker.version_id,
        ..Default::default()
    };
    let (retained, _) = pools.server_pools[0]
        .get_object_info_full(&ctx, MOVING_BUCKET, MOVING_OBJECT, options.clone())
        .await;
    assert!(retained.delete_marker);
    let (missing, error) = pools.server_pools[1]
        .get_object_info_full(&ctx, MOVING_BUCKET, MOVING_OBJECT, options)
        .await;
    assert!(!missing.delete_marker);
    assert!(crate::is_err_version_not_found(&error.unwrap()));
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_read_denial_during_copy_keeps_the_listed_source_version_pending() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, disk| {
            if pool == 0 {
                disk.version_read_failure = Some((MOVING_OBJECT.into(), StorageError::DiskAccessDenied));
            }
        },
    );
    let ctx = Ctx::background();
    write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    assert!(pools.decommission_in_background(&ctx, 0).await.is_err());

    let error = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap_err();
    assert!(crate::is_err_object_not_found(&error), "{error:#}");
    let meta = pools.pool_meta.read();
    assert_eq!(meta.pending_buckets(0).len(), 1);
    assert_eq!(
        meta.pools[0].decommission.as_ref().unwrap().items_decommission_failed,
        1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unreadable_source_verification_keeps_the_bucket_resumable() {
    let volumes = [VolInfo {
        name: MOVING_BUCKET.into(),
        ..Default::default()
    }];
    let pools = configured_memory_pools(2, &volumes, |pool, index, disk| {
        if pool == 0 && index == 0 {
            disk.raw_read_failure = Some((MOVING_OBJECT.into(), StorageError::DiskAccessDenied));
        }
    });
    let ctx = Ctx::background();
    let original = write_moving_object(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    let result = tokio::time::timeout(
        std::time::Duration::from_secs(4),
        pools.decommission_in_background(&ctx, 0),
    )
    .await
    .unwrap();
    let error = result.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied), "{error:#}");
    assert_eq!(pools.pool_meta.read().pending_buckets(0).len(), 1);
    let destination = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap();
    assert_eq!(destination.e_tag, original.e_tag);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_retries_a_temporary_listing_error_without_retiring_the_bucket_early() {
    let volumes = [VolInfo {
        name: MOVING_BUCKET.into(),
        ..Default::default()
    }];
    let pools = configured_memory_pools(2, &volumes, |pool, _, disk| {
        if pool == 0 {
            disk.walk_failures.get_mut().push_back(StorageError::DiskAccessDenied);
        }
    });
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    tokio::time::timeout(
        std::time::Duration::from_secs(6),
        pools.decommission_in_background(&ctx, 0),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(pools.pool_meta.read().is_bucket_decommissioned(0, MOVING_BUCKET));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_volume_removed_from_all_source_drives_can_be_retired() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, drive| {
            if pool == 0 {
                drive.walk_failures.get_mut().push_back(StorageError::VolumeNotFound);
            }
        },
    );
    let ctx = Ctx::background();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);
    let mut removed = TestDrive::new("/data/removed-volume");
    removed.failure = Some(StorageError::VolumeNotFound);
    let disk: Arc<dyn StorageAPI> = Arc::new(removed);
    assert!(pools.check_drive_empty(&ctx, &disk, &photos()).await.unwrap());

    pools.decommission_in_background(&ctx, 0).await.unwrap();

    assert!(pools.pool_meta.read().is_bucket_decommissioned(0, MOVING_BUCKET));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn unreadable_usage_cache_does_not_strand_the_system_metadata_bucket() {
    let key = format!("{}/{}", crate::BUCKET_META_PREFIX, crate::DATA_USAGE_CACHE_NAME);
    let pools = configured_memory_pools(2, &[], |pool, _, drive| {
        if pool == 0 {
            let denied = Some((key.clone(), StorageError::DiskAccessDenied));
            drive.version_read_failure = denied.clone();
            drive.raw_read_failure = denied;
        }
    });
    let ctx = Ctx::background();
    let bucket = DecomBucketInfo {
        name: pools.sys().meta().into(),
        prefix: crate::BUCKET_META_PREFIX.into(),
    };
    crate::save_config(&ctx, pools.server_pools[0].as_ref(), &key, b"cached usage")
        .await
        .unwrap();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    assert_eq!(
        pools
            .decommission_pool_walk(&ctx, 0, &pools.server_pools[0], &bucket)
            .await
            .unwrap(),
        0
    );
    pools.check_after_decom_bucket(&ctx, 0, &bucket).await.unwrap();

    let config = crate::read_config_with_metadata(&ctx, pools.server_pools[1].as_ref(), &key, Default::default()).await;
    assert!(matches!(config, Err(error) if s3lite_errkit::has(&error, &crate::ConfigError::NotFound)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unreadable_bucket_metadata_object_keeps_the_system_bucket_pending() {
    let key = format!("{}/{MOVING_BUCKET}/.metadata.bin", crate::BUCKET_META_PREFIX);
    let pools = configured_memory_pools(2, &[], |pool, _, drive| {
        if pool == 0 {
            let denied = Some((key.clone(), StorageError::DiskAccessDenied));
            drive.version_read_failure = denied.clone();
            drive.raw_read_failure = denied;
        }
    });
    let ctx = Ctx::background();
    let bucket = DecomBucketInfo {
        name: pools.sys().meta().into(),
        prefix: crate::BUCKET_META_PREFIX.into(),
    };
    crate::save_config(&ctx, pools.server_pools[0].as_ref(), &key, b"bucket metadata")
        .await
        .unwrap();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, std::slice::from_ref(&bucket));

    let error = pools.decommission_in_background(&ctx, 0).await.unwrap_err();

    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied), "{error:#}");
    assert_eq!(pools.pool_meta.read().pending_buckets(0)[0].string(), bucket.string());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_applies_due_expiry_before_retiring_a_source_version() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ARCHIVE);
    let events = record_notifications(&pools);
    write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_000_000, 0)).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        pools.decommission_pool(&ctx, 0, &pools.server_pools[0], &photos()),
    )
    .await
    .unwrap()
    .unwrap();
    assert_expired_from_pools(&pools, &ctx).await;
    assert_eq!(events.0.lock()[0].object.name, MOVING_OBJECT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_expires_all_versions_when_the_key_has_no_remote_copy() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ALL_ARCHIVE_VERSIONS);
    record_notifications(&pools);
    write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_000_000, 0)).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &photos())
        .await
        .unwrap();

    assert_expired_from_pools(&pools, &ctx).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_moves_data_when_current_expiry_would_only_create_a_marker() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ARCHIVE);
    let original = write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_000_000, 0)).await;
    enable_versioning(&pools, MOVING_BUCKET);
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    let bucket = photos();
    tokio::time::timeout(
        std::time::Duration::from_secs(3),
        pools.decommission_pool(&ctx, 0, &pools.server_pools[0], &bucket),
    )
    .await
    .unwrap()
    .unwrap();

    assert_object_moved(&pools, &original).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_preserves_an_expired_key_whose_other_pool_has_a_tiered_version() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let older = write_tiered_revision(&pools, &ctx, 1, MOVING_OBJECT).await;
    let current = write_moving_object_at(&pools, &ctx, Timestamp::from_secs_nanos(1_700_086_400, 0)).await;
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ALL_ARCHIVE_VERSIONS);
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &photos())
        .await
        .unwrap();

    assert_object_moved(&pools, &current).await;
    let options = crate::ObjectOptions {
        version_id: older.version_id,
        ..Default::default()
    };
    let remote = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, options)
        .await
        .unwrap();
    assert_eq!(remote.transitioned_object.name, older.transitioned_obj_name);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn decommission_expires_a_restored_copy_and_keeps_the_tier_reference() {
    let pools = in_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
    );
    let ctx = Ctx::background();
    let lifecycle = EXPIRE_ARCHIVE.replace("<Prefix>archive/</Prefix>", "<Prefix>ordinary/</Prefix>");
    set_lifecycle(&pools, MOVING_BUCKET, &lifecycle);
    record_notifications(&pools);
    let restored = write_expired_restore(&pools, &ctx).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();

    pools
        .decommission_pool(&ctx, 0, &pools.server_pools[0], &photos())
        .await
        .unwrap();

    let options = crate::ObjectOptions {
        version_id: TIERED_ID.into(),
        ..Default::default()
    };
    let moved = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options.clone())
        .await
        .unwrap();
    assert_eq!(moved.transitioned_object.version_id, restored.transition_version_id);
    let absent = pools.server_pools[0]
        .get_object_info(&ctx, MOVING_BUCKET, TIERED_OBJECT, options)
        .await
        .unwrap_err();
    assert!(crate::is_err_version_not_found(&absent));
}

#[tokio::test]
async fn a_stopped_decommission_leaves_the_next_bucket_pending() {
    let pools = offline_pools(2);
    let ctx = Ctx::background().child();
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    let bucket = photos();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, std::slice::from_ref(&bucket));
    ctx.cancel();

    let failure = pools.decommission_in_background(&ctx, 0).await.unwrap_err();
    assert!(s3lite_ctx::is_canceled(&failure));
    assert!(pools.verify_decommission(&Ctx::background(), &ctx, 0).await);
    assert_eq!(pools.pool_meta.read().pending_buckets(0)[0].name, bucket.name);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cancelled_decommission_reports_cancellation_even_after_its_last_bucket_finishes() {
    let ctx = Ctx::background().child();
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, _, drive| {
            if pool == 0 {
                drive.cancel_after_rename = Some((crate::POOL_META_NAME.into(), ctx.clone()));
            }
        },
    );
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    let failure = pools.decommission_in_background(&ctx, 0).await.unwrap_err();

    assert!(s3lite_ctx::is_canceled(&failure));
    assert!(pools.pool_meta.read().is_bucket_decommissioned(0, MOVING_BUCKET));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_expired_listing_of_a_removed_tiered_revision_does_not_purge_the_surviving_key() {
    let pools = configured_memory_pools(
        2,
        &[VolInfo {
            name: MOVING_BUCKET.into(),
            ..Default::default()
        }],
        |pool, index, drive| {
            if pool == 0 {
                *drive.initial_walk_entries.get_mut() = Some(listing_of_removed_tiered_version(index));
            }
        },
    );
    let ctx = Ctx::background();
    set_lifecycle(&pools, MOVING_BUCKET, EXPIRE_ALL_ARCHIVE_VERSIONS);
    record_notifications(&pools);
    let retained = write_moving_revision(&pools, &ctx, 1, Timestamp::from_secs_nanos(1_700_086_400, 0)).await;
    let space = pools.get_decommission_pool_space_info(0).await.unwrap();
    pools.pool_meta.write().decommission(0, space).unwrap();
    pools.pool_meta.write().queue_buckets(0, &[photos()]);

    pools.decommission_in_background(&ctx, 0).await.unwrap();

    let observed = pools.server_pools[1]
        .get_object_info(&ctx, MOVING_BUCKET, MOVING_OBJECT, Default::default())
        .await
        .unwrap();
    assert_eq!(observed.mod_time, retained.mod_time);
    assert!(pools.pool_meta.read().is_bucket_decommissioned(0, MOVING_BUCKET));
}
