use super::*;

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
