use super::*;

#[tokio::test]
async fn removing_cached_buckets_drops_their_monitors_and_forgets_only_their_inflight_loads() {
    use s3lite_kernel::internal::bucket::bandwidth::{BucketMeasurement, BucketOptions};
    use tokio::sync::oneshot;

    let sys = in_memory_metadata_sys();
    let monitor = clock_free_bucket_monitor(&sys);
    let keep = "kept-bucket";
    let retire = "retired-bucket";
    for name in [keep, retire] {
        sys.set(
            name,
            BucketMetadata {
                name: name.to_string(),
                ..Default::default()
            },
        );
        for target in ["primary", "backup"] {
            let key = BucketOptions {
                name: name.to_string(),
                replication_arn: target.to_string(),
            };
            monitor
                .buckets_measurement
                .write()
                .insert(key, Arc::new(BucketMeasurement::default()));
        }
    }
    sys.rw_mutex.write().note_load_failure("failed-bucket");
    sys.rw_mutex.write().note_load_failure("other-failure");

    let (finish, wait) = oneshot::channel();
    let mut previous = sys.group.work(retire, || async move {
        wait.await.unwrap();
        (
            BucketMetadata {
                name: "previous-load".into(),
                ..Default::default()
            },
            None,
        )
    });
    let mut retained = sys.group.work(keep, || async {
        std::future::pending::<(BucketMetadata, Option<s3lite_errkit::Shared>)>().await
    });
    assert!(futures::poll!(&mut previous).is_pending());
    assert!(futures::poll!(&mut retained).is_pending());

    let registry: &dyn crate::BucketMetadataRegistry = &sys;
    registry.remove_entries(&[retire.to_string(), "failed-bucket".to_string()]);
    assert_eq!(registry.count(), 1);
    assert_eq!(sys.get_value(keep).0.name, keep);
    assert!(sys.get_value(retire).1.is_err());
    assert!(!sys.rw_mutex.read().load_failed.contains_key("failed-bucket"));
    assert!(sys.rw_mutex.read().load_failed.contains_key("other-failure"));

    let measures = monitor.buckets_measurement.read();
    assert_eq!(measures.len(), 2);
    assert!(measures.keys().all(|key| key.name == keep));
    drop(measures);

    let mut replacement = sys.group.work(retire, || async {
        (
            BucketMetadata {
                name: "replacement-load".into(),
                ..Default::default()
            },
            None,
        )
    });
    let std::task::Poll::Ready(((fresh, error), shared)) = futures::poll!(&mut replacement) else {
        panic!("a new load must be independent of the removed bucket's pending load");
    };
    assert_eq!(fresh.name, "replacement-load");
    assert!(error.is_none() && !shared);

    let mut follower = sys.group.work(keep, || async {
        panic!("the retained bucket must still share its pending load")
    });
    assert!(futures::poll!(&mut follower).is_pending());
    finish.send(()).unwrap();
    let ((old, error), shared) = previous.await;
    assert_eq!(old.name, "previous-load");
    assert!(error.is_none() && !shared);
    assert!(sys.get_value(retire).1.is_err());
}

#[test]
fn pruning_stale_buckets_preserves_resident_and_failed_entries_still_on_disk() {
    use s3lite_kernel::internal::bucket::bandwidth::{BucketMeasurement, BucketOptions};
    use s3lite_s3client::pkg::set::create_string_set;
    use std::sync::atomic::Ordering;

    let sys = in_memory_metadata_sys();
    let monitor = clock_free_bucket_monitor(&sys);
    let ready = "current-bucket";
    let stale = "stale-bucket";
    let ready_key = BucketOptions {
        name: ready.to_string(),
        replication_arn: "primary".to_string(),
    };
    let measurement = Arc::new(BucketMeasurement::default());
    measurement.increment_bytes(42);
    monitor
        .buckets_measurement
        .write()
        .insert(ready_key.clone(), measurement.clone());
    monitor.buckets_measurement.write().insert(
        BucketOptions {
            name: stale.to_string(),
            replication_arn: "primary".to_string(),
        },
        Arc::new(BucketMeasurement::default()),
    );
    for name in [ready, stale] {
        sys.set(
            name,
            BucketMetadata {
                name: name.to_string(),
                ..Default::default()
            },
        );
    }
    for name in ["retry-on-disk", "deleted-while-failed"] {
        sys.rw_mutex.write().note_load_failure(name);
    }
    let disk = create_string_set([ready, "retry-on-disk"]);
    sys.remove_stale_buckets(&disk);
    sys.remove_stale_buckets(&disk);

    assert_eq!(sys.count(), 1);
    assert_eq!(sys.get_value(ready).0.name, ready);
    assert!(sys.get_value(stale).1.is_err());
    let cached = sys.rw_mutex.read();
    assert_eq!(cached.load_failed.len(), 1);
    assert!(cached.load_failed.contains_key("retry-on-disk"));
    let measures = monitor.buckets_measurement.read();
    assert_eq!(measures.len(), 1);
    assert!(Arc::ptr_eq(&measures[&ready_key], &measurement));
    assert_eq!(measures[&ready_key].bytes_since_last_window.load(Ordering::SeqCst), 42);
}

#[tokio::test]
async fn metadata_versioning_has_a_local_system_default_and_reports_unavailable_bucket_configuration() {
    let sys = Arc::new(in_memory_metadata_sys());
    let app = sys.app;
    app.buckets.bucket_metadata_sys.svc_set(Some(sys.clone()));
    assert!(Arc::ptr_eq(
        &crate::concrete_bucket_metadata_sys(&app.buckets.bucket_metadata_sys),
        &sys
    ));

    let versioning = crate::new_bucket_versioning_sys_over(&app.buckets.bucket_metadata_sys, app.host_ports());
    let queries: &dyn crate::BucketVersioningQueries = &versioning;
    let system_name = sys.sys.meta();
    let defaults = queries.get_value(system_name).await.unwrap();
    assert_eq!(defaults.xmlns, "http://s3.amazonaws.com/doc/2006-03-01/");
    assert!(!queries.enabled(system_name).await);
    assert!(!queries.suspended(system_name).await);
    assert!(!queries.prefix_enabled(system_name, "reports/item").await);
    assert!(!queries.prefix_suspended(system_name, "reports/item").await);
    let error = queries.get_value("ordinary-bucket").await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
}

#[tokio::test]
async fn installed_quota_guard_ignores_unknown_sizes_but_preserves_metadata_failures_for_writes() {
    use s3lite_kernel::domain::kernel::cachevalue;
    use std::time::Duration;

    let sys = Arc::new(in_memory_metadata_sys());
    let app = sys.app;
    let ctx = Ctx::background();
    app.buckets.bucket_metadata_sys.svc_set(Some(sys));
    let name = "archive-bucket";
    crate::enforce_bucket_quota_hard(&app.buckets, &ctx, name, 100)
        .await
        .unwrap();

    let usage = cachevalue::new();
    let quota = Arc::new(crate::new_bucket_quota_sys_over(
        &app.buckets.bucket_metadata_sys,
        usage.clone(),
        &app.infra,
    ));
    app.buckets.bucket_quota_sys.svc_set(Some(quota.clone()));
    crate::enforce_bucket_quota_hard(&app.buckets, &ctx, name, -1)
        .await
        .unwrap();
    let error = crate::enforce_bucket_quota_hard(&app.buckets, &ctx, name, 100)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
    let error = crate::load_usage_within_deadline(None, Duration::from_secs(2))
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
    assert!(!usage.once.is_completed());
    quota.initialize(None);
    assert!(usage.once.is_completed());
}

#[tokio::test]
async fn metadata_narrow_readers_and_update_wrappers_propagate_an_uninitialized_object_layer() {
    let sys = Arc::new(in_memory_metadata_sys());
    let app = sys.app;
    app.buckets.bucket_metadata_sys.svc_set(Some(sys.clone()));
    let ctx = Ctx::background();
    let name = "archive-bucket";

    let policy = crate::new_policy_sys_over(&app.buckets.bucket_metadata_sys);
    let object_lock = crate::new_bucket_object_lock_sys_over(&app.buckets.bucket_metadata_sys);
    let encryption = crate::new_bucket_sse_config_sys(&app.buckets.bucket_metadata_sys);
    let policy_queries: &dyn crate::BucketPolicyQueries = &policy;
    let lock_queries: &dyn crate::BucketObjectLockQueries = &object_lock;
    let encryption_queries: &dyn crate::BucketEncryptionQueries = encryption.as_ref();
    let updates: &dyn crate::BucketConfigUpdates = sys.as_ref();
    let update_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    for error in [
        policy_queries.get_value(name).await.err().unwrap(),
        lock_queries.get_value(name).await.err().unwrap(),
        encryption_queries.get_value(name).await.err().unwrap(),
        updates
            .update(&ctx, name, crate::BUCKET_NOTIFICATION_CONFIG, Vec::new())
            .await
            .unwrap_err(),
        updates
            .delete(&ctx, name, crate::BUCKET_LIFECYCLE_CONFIG)
            .await
            .unwrap_err(),
        updates
            .update_expiry_lc_config(&ctx, name, None, update_time)
            .await
            .unwrap_err(),
    ] {
        assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized), "{error}");
    }
    let registry: Arc<dyn crate::BucketMetadataRegistry> = sys.clone();
    let error = registry
        .initialize(&ctx, vec![name.to_string()], None)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized));
    assert!(sys.obj_api.read().is_none());
    assert!(!sys.initialized());
    assert_eq!(sys.count(), 0);
}
