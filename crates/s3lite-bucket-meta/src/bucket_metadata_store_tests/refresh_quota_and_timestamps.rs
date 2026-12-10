use super::*;

#[tokio::test]
async fn refresh_keeps_resident_entries_on_list_failure_and_prunes_them_after_a_successful_list() {
    use crate::new_dynamic_sleeper;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    let bucket = "retained-bucket";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let registries = targets::install(&sys);
    sys.set(
        "retired-bucket",
        BucketMetadata {
            name: "retired-bucket".into(),
            ..Default::default()
        },
    );
    let monitor = s3lite_kernel::internal::bucket::bandwidth::Monitor {
        buckets_throttle: Default::default(),
        buckets_measurement: Default::default(),
        bucket_moving_avg_ticker: Default::default(),
        ctx: Ctx::background().to_token(),
        node_count: 1,
    };
    sys.repl.bucket_monitor.svc_set(Some(Arc::new(monitor)));
    let obj_api: Arc<dyn ObjectLayer> = store.clone();
    let sleeper = new_dynamic_sleeper(0.0, Duration::ZERO, false);
    let ctx = Ctx::background();

    store.list_fails.store(true, Ordering::Relaxed);
    sys.refresh_all_buckets(&ctx, &obj_api, &sleeper).await;
    assert!(sys.get_value("retired-bucket").1.is_ok());
    assert!(sys.get_value(bucket).1.is_err());
    store.list_fails.store(false, Ordering::Relaxed);
    sys.refresh_all_buckets(&ctx, &obj_api, &sleeper).await;
    assert!(sys.get_value("retired-bucket").1.is_err());
    assert_eq!(sys.get_value(bucket).0.created, created);
    assert_eq!(*registries.notifications.lock().unwrap(), [created]);
    assert_eq!(*store.events.lock().unwrap(), ["list_buckets", "list_buckets", "read"]);
}

#[tokio::test(start_paused = true)]
async fn distributed_refresh_waits_for_its_first_period_and_stops_on_cancellation() {
    use s3lite_types::cmd::PoolEndpoints;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    let bucket = "distributed-bucket";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created,
            ..Default::default()
        },
    ));
    let sys = Arc::new(sys_with_store(store.clone()));
    sys.app.cells.rt.endpoints.write().0.push(PoolEndpoints {
        set_count: 1,
        ..Default::default()
    });
    sys.app.cells.rt.is_dist_erasure.store(true, Ordering::Relaxed);
    let registries = targets::install(&sys);
    let ctx = Ctx::background().child();
    sys.initialize(&ctx, Vec::new(), Some(store.clone())).await.unwrap();
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(899)).await;
    tokio::task::yield_now().await;
    assert!(store.events.lock().unwrap().is_empty());

    tokio::time::advance(Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert_eq!(sys.get_value(bucket).0.created, created);
    assert_eq!(*registries.replications.lock().unwrap(), [created]);
    ctx.cancel();
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(1_800)).await;
    tokio::task::yield_now().await;
    assert_eq!(*store.events.lock().unwrap(), ["list_buckets", "read"]);
}

#[tokio::test]
async fn a_missing_bucket_cannot_supply_a_creation_time_for_replication() {
    use std::sync::atomic::Ordering;

    let bucket = "lost-bucket";
    let store = Arc::new(MetadataStore::new(bucket, BucketMetadata::default()));
    let sys = sys_with_store(store.clone());
    let ctx = Ctx::background();
    let obj_api: Arc<dyn ObjectLayer> = store.clone();
    store.missing_bucket.store(true, Ordering::Relaxed);
    let mut metadata = BucketMetadata {
        name: bucket.into(),
        ..Default::default()
    };
    let change = BucketConfigChange::new(bucket, BUCKET_TAGGING_CONFIG, Vec::new());
    let error = sys
        .apply_change(&ctx, &obj_api, &mut metadata, &change)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::BucketNotFound>(&error).is_some());
    assert!(metadata.created.is_zero());
    assert_eq!(*store.events.lock().unwrap(), ["get_bucket_info"]);
}

#[tokio::test]
async fn quota_rejects_writes_at_the_limit_and_allows_writes_below_it() {
    let bucket = "limited-bucket";
    let ctx = Ctx::background();
    let store = Arc::new(MetadataStore::new(bucket, BucketMetadata::default()));
    let sys = Arc::new(sys_with_store(store.clone()));
    let quota = Arc::new(admin_types::BucketQuota {
        type_: admin_types::HARD_QUOTA,
        size: 100,
        ..Default::default()
    });
    sys.set(
        bucket,
        BucketMetadata {
            name: bucket.into(),
            quota_config: Some(quota.clone()),
            ..Default::default()
        },
    );
    sys.app.buckets.bucket_metadata_sys.svc_set(Some(sys.clone()));
    let usage = DataUsageInfo {
        bucket_sizes: [(bucket.into(), 75)].into(),
        ..Default::default()
    };
    *store.usage.lock().unwrap() = Some(serde_json::to_vec(&usage).unwrap());
    let quota_sys = crate::new_bucket_quota_sys_over(
        &sys.app.buckets.bucket_metadata_sys,
        sys.app.buckets.bucket_storage_cache.clone(),
        &sys.app.infra,
    );
    let port: &dyn crate::BucketQuotaQueries = &quota_sys;
    assert_eq!(port.get_value(&ctx, bucket).await.unwrap().unwrap().size, 100);
    let error = port.enforce_quota_hard(&ctx, bucket, 100).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::BucketQuotaExceeded>(&error).is_some());
    assert!(store.events.lock().unwrap().is_empty());
    assert_eq!(port.get_bucket_usage_info(&ctx, bucket).await.size, 75);
    assert!(port.enforce_quota_hard(&ctx, bucket, 24).await.is_ok());
    sys.set("unlimited-bucket", BucketMetadata::default());
    assert!(port.enforce_quota_hard(&ctx, "unlimited-bucket", 200).await.is_ok());
    sys.set(
        "usage-unknown",
        BucketMetadata {
            quota_config: Some(quota),
            ..Default::default()
        },
    );
    assert!(port.enforce_quota_hard(&ctx, "usage-unknown", 99).await.is_ok());
    let error = port.enforce_quota_hard(&ctx, bucket, 25).await.unwrap_err();
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::BucketQuotaExceeded>(&error).is_some());
    assert_eq!(*store.events.lock().unwrap(), ["read_usage"]);
}

#[tokio::test(start_paused = true)]
async fn quota_returns_empty_usage_if_its_backend_fails_or_exceeds_the_deadline() {
    use std::time::Duration;

    let ctx = Ctx::background();
    let bucket = "unknown-usage";
    let store = Arc::new(MetadataStore::new(bucket, BucketMetadata::default()));
    let sys = sys_with_store(store.clone());
    let quota_sys = crate::new_bucket_quota_sys_over(
        &sys.app.buckets.bucket_metadata_sys,
        sys.app.buckets.bucket_storage_cache.clone(),
        &sys.app.infra,
    );
    assert_eq!(quota_sys.get_bucket_usage_info(&ctx, bucket).await.size, 0);
    assert_eq!(*store.events.lock().unwrap(), ["read_usage", "read_usage"]);
    let error = crate::load_usage_within_deadline(None, Duration::from_secs(1))
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(
        &error,
        &s3lite_types::domain::types::PeerError::ServerNotInitialized
    ));

    let unavailable = Arc::new(MetadataStore::new(bucket, BucketMetadata::default()));
    unavailable
        .usage_times_out
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let sys = sys_with_store(unavailable);
    let quota_sys = crate::new_bucket_quota_sys_over(
        &sys.app.buckets.bucket_metadata_sys,
        sys.app.buckets.bucket_storage_cache.clone(),
        &sys.app.infra,
    );
    assert_eq!(quota_sys.get_bucket_usage_info(&ctx, bucket).await.size, 0);

    let mut delayed = MetadataStore::new(bucket, BucketMetadata::default());
    delayed.read_gate = Some(Arc::new(Notify::new()));
    let sys = sys_with_store(Arc::new(delayed));
    let mut quota_sys = crate::new_bucket_quota_sys_over(
        &sys.app.buckets.bucket_metadata_sys,
        sys.app.buckets.bucket_storage_cache.clone(),
        &sys.app.infra,
    );
    quota_sys.usage_deadline = Duration::from_secs(1);
    assert_eq!(quota_sys.get_bucket_usage_info(&ctx, bucket).await.size, 0);
}
