use super::*;

pub(super) fn photos() -> DecomBucketInfo {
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
