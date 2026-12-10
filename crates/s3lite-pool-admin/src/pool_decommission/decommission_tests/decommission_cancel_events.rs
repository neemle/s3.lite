use super::*;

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
