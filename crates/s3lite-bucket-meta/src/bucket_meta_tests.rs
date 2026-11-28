use crate::bucket_metadata_replication::canonical_bucket_policy_json;
use crate::lowered::{BucketMetadataSysData, lifecycle_delete_config};
use crate::{BucketConfigChange, BucketMetadata};
use s3lite_bucket_rules::internal::bucket::lifecycle::Lifecycle;
use s3lite_bucket_rules::internal::bucket::cors;
use s3lite_service_core::cmd::AppState;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::domain::types::PeerError;
use std::sync::Arc;

fn in_memory_metadata_sys() -> crate::BucketMetadataSys {
    let app = Box::leak(Box::new(AppState::new()));
    crate::new_bucket_metadata_sys(app)
}

#[test]
fn bucket_policy_json_canonicalizes_keys_and_array_values() {
    assert_eq!(canonical_bucket_policy_json(b"  \n \t").unwrap(), None);

    let input = br#" { "Version":"2012-10-17", "Statement":[{"Sid":"z","Action":["s3:PutObject","s3:GetObject"],"Effect":"Allow"}] } "#;
    let canonical = canonical_bucket_policy_json(input).unwrap().unwrap();
    assert_eq!(
        canonical,
        br#"{"Statement":[{"Action":["s3:GetObject","s3:PutObject"],"Effect":"Allow","Sid":"z"}],"Version":"2012-10-17"}"#
    );
    assert_eq!(canonical_bucket_policy_json(&canonical).unwrap(), Some(canonical));
    assert!(canonical_bucket_policy_json(b"{").is_err());
}

#[test]
fn lifecycle_delete_only_emits_a_tombstone_when_expiry_rules_exist() {
    assert!(lifecycle_delete_config(b"").unwrap().is_empty());

    let no_expiry = br#"<LifecycleConfiguration><Rule><ID>keep</ID><Status>Enabled</Status></Rule></LifecycleConfiguration>"#;
    assert!(lifecycle_delete_config(no_expiry).unwrap().is_empty());

    let expiry = br#"<LifecycleConfiguration><Rule><ID>expire</ID><Status>Enabled</Status><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>"#;
    let tombstone = lifecycle_delete_config(expiry).unwrap();
    let decoded = Lifecycle::unmarshal_xml_bytes(&tombstone).unwrap();
    assert!(decoded.rules.is_empty());
    assert!(decoded.expiry_updated_at.is_some());
    assert!(lifecycle_delete_config(b"<LifecycleConfiguration").is_err());
}

#[test]
fn load_failures_track_only_nonresident_buckets_and_clear_idempotently() {
    let mut data = BucketMetadataSysData::default();
    data.metadata_map.insert("resident".to_string(), BucketMetadata::default());

    data.note_load_failure("missing");
    data.note_load_failure("resident");
    assert!(data.load_failed.contains_key("missing"));
    assert!(!data.load_failed.contains_key("resident"));

    data.clear_load_failure("missing");
    data.clear_load_failure("missing");
    assert!(data.load_failed.is_empty());
}

#[test]
fn resident_cors_answers_with_its_timestamp_and_reports_each_nonresident_state() {
    let sys = in_memory_metadata_sys();
    let timestamp = Timestamp::from_secs_nanos(1_700_000_000, 123);
    let xml = br#"<CORSConfiguration><CORSRule><AllowedOrigin>https://example.test</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"#;
    let cors = Arc::new(cors::parse_bucket_cors_config(xml.as_slice()).unwrap());
    let mut resident = BucketMetadata::default();
    resident.cors_config = Some(cors.clone());
    resident.cors_config_updated_at = timestamp;
    sys.rw_mutex.write().metadata_map.insert("cors-bucket".to_string(), resident);

    let (actual, actual_timestamp) = sys.get_resident_cors_config("cors-bucket").unwrap();
    assert!(Arc::ptr_eq(&actual, &cors));
    assert_eq!(actual_timestamp, timestamp);

    let error = sys.get_resident_cors_config("missing-at-startup").unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::BucketMetadataError::BucketMetadataNotInitialized));
    {
        let mut data = sys.rw_mutex.write();
        data.initialized = true;
        data.note_load_failure("failed-to-load");
    }
    let error = sys.get_resident_cors_config("failed-to-load").unwrap_err();
    assert!(s3lite_errkit::has(&error, &crate::BucketMetadataError::BucketMetadataNotInitialized));

    for name in ["missing-after-startup", "bad/name"] {
        let error = sys.get_resident_cors_config(name).unwrap_err();
        assert!(s3lite_errkit::has(&error, &s3lite_etcd::cmd::ConfigError::NotFound), "{name}: {error}");
    }

    sys.rw_mutex.write().metadata_map.insert("no-cors".to_string(), BucketMetadata::default());
    let error = sys.get_resident_cors_config("no-cors").unwrap_err();
    assert!(s3lite_errkit::has(&error, &s3lite_etcd::cmd::ConfigError::NotFound));

    let mut invalid = BucketMetadata::default();
    invalid.cors_config_err = Some(s3lite_errkit::Shared::new(anyhow::anyhow!("stored CORS parse error")));
    sys.rw_mutex.write().metadata_map.insert("invalid-cors".to_string(), invalid);
    let error = sys.get_resident_cors_config("invalid-cors").unwrap_err();
    assert_eq!(error.to_string(), "stored CORS parse error");
}

#[test]
fn bucket_metadata_cache_set_get_and_failure_clear_are_memory_backed() {
    let sys = in_memory_metadata_sys();
    sys.set("keep", BucketMetadata { name: "keep".to_string(), ..Default::default() });
    sys.set("stale", BucketMetadata { name: "stale".to_string(), ..Default::default() });
    sys.set(sys.sys.meta(), BucketMetadata::default());
    assert_eq!(sys.count(), 2, "system metadata names are not cached as buckets");
    let (kept, result) = sys.get_value("keep");
    result.unwrap();
    assert_eq!(kept.name, "keep");
    let (_, missing) = sys.get_value("not-resident");
    assert!(s3lite_errkit::has(&missing.unwrap_err(), &s3lite_etcd::cmd::ConfigError::NotFound));

    sys.rw_mutex.write().note_load_failure("retry");
    assert!(sys.rw_mutex.read().load_failed.contains_key("retry"));
    sys.set("retry", BucketMetadata { name: "retry".to_string(), ..Default::default() });
    assert!(!sys.rw_mutex.read().load_failed.contains_key("retry"));
    assert_eq!(sys.count(), 3);
}

#[test]
fn lifecycle_deletion_of_missing_and_transition_only_documents_is_empty() {
    assert!(lifecycle_delete_config(b"").unwrap().is_empty());
    let transition_only = br#"<LifecycleConfiguration><Rule><ID>transition</ID><Status>Enabled</Status><Transition><Days>30</Days><StorageClass>ARCHIVE</StorageClass></Transition></Rule></LifecycleConfiguration>"#;
    assert!(lifecycle_delete_config(transition_only).unwrap().is_empty());
    assert!(lifecycle_delete_config(b"<LifecycleConfiguration").is_err());
}

#[test]
fn metadata_reset_clears_cached_values_and_failures_while_retaining_initialization() {
    let sys = in_memory_metadata_sys();
    assert!(!sys.initialized());
    sys.set("bucket-one", BucketMetadata { name: "bucket-one".to_string(), ..Default::default() });
    {
        let mut state = sys.rw_mutex.write();
        state.note_load_failure("bucket-two");
        state.initialized = true;
    }
    assert!(sys.initialized());
    assert_eq!(sys.count(), 1);

    sys.reset();
    sys.reset();

    assert!(sys.initialized());
    assert_eq!(sys.count(), 0);
    assert!(sys.rw_mutex.read().load_failed.is_empty());
    let (fallback, result) = sys.get_value("bucket-one");
    assert_eq!(fallback.name, "bucket-one");
    assert!(s3lite_errkit::has(&result.unwrap_err(), &s3lite_etcd::cmd::ConfigError::NotFound));
}

#[tokio::test]
async fn document_changes_use_the_supplied_time_and_touch_only_the_selected_fields() {
    let sys = in_memory_metadata_sys();
    let initial = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let notification_at = Timestamp::from_secs_nanos(1_700_000_001, 1);
    let lifecycle_at = Timestamp::from_secs_nanos(1_700_000_002, 2);
    let replication_at = Timestamp::from_secs_nanos(1_700_000_003, 3);
    let targets_at = Timestamp::from_secs_nanos(1_700_000_004, 4);
    let mut metadata = BucketMetadata {
        name: "archive".to_string(),
        created: initial,
        bucket_targets_config_meta_json: b"old encryption metadata".to_vec(),
        ..Default::default()
    };
    let notification = b"<NotificationConfiguration/>";
    let lifecycle = b"<LifecycleConfiguration/>";
    let replication = b"<ReplicationConfiguration/>";
    let targets = br#"{"targets":[]}"#;
    for (name, document, time) in [
        (crate::BUCKET_NOTIFICATION_CONFIG, notification.as_slice(), notification_at),
        (crate::BUCKET_LIFECYCLE_CONFIG, lifecycle.as_slice(), lifecycle_at),
        (crate::BUCKET_REPLICATION_CONFIG, replication.as_slice(), replication_at),
        (crate::BUCKET_TARGETS_FILE, targets.as_slice(), targets_at),
    ] {
        let change = BucketConfigChange::new("archive", name, document.to_vec());
        sys.apply_other_config(&mut metadata, &change, time).await.unwrap();
    }
    let unknown = BucketConfigChange::new("archive", "unknown.xml", b"replacement".to_vec());
    assert_eq!(sys.apply_other_config(&mut metadata, &unknown, initial).await.unwrap_err().to_string(), "Unknown bucket archive metadata update requested unknown.xml");

    assert_eq!(metadata.name, "archive");
    assert_eq!(metadata.created, initial);
    assert_eq!(metadata.notification_config_xml.as_slice(), notification);
    assert_eq!(metadata.notification_config_updated_at, notification_at);
    assert_eq!(metadata.lifecycle_config_xml.as_slice(), lifecycle);
    assert_eq!(metadata.lifecycle_config_updated_at, lifecycle_at);
    assert_eq!(metadata.replication_config_xml.as_slice(), replication);
    assert_eq!(metadata.replication_config_updated_at, replication_at);
    assert_eq!(metadata.bucket_targets_config_json.as_slice(), targets);
    assert_eq!(metadata.bucket_targets_config_updated_at, targets_at);
    assert!(metadata.bucket_targets_config_meta_json.is_empty());
    assert_eq!(metadata.bucket_targets_config_meta_updated_at, targets_at);
    assert!(metadata.policy_config_json.is_empty());
}

#[tokio::test]
async fn document_readers_and_writers_report_unavailable_storage_without_changing_the_cache() {
    let sys = in_memory_metadata_sys();
    let context = Ctx::background();
    let created = Timestamp::from_secs_nanos(1_700_000_000, 321);
    let bucket = "resident-bucket";
    sys.set(bucket, BucketMetadata { name: bucket.to_string(), created, ..Default::default() });

    let (fallback, reloaded, result) = sys.get_config(&context, bucket).await;
    assert_eq!(fallback.name, bucket);
    assert!(!reloaded);
    assert!(s3lite_errkit::has(&result.unwrap_err(), &PeerError::ServerNotInitialized));

    let documents: &dyn crate::BucketConfigDocuments = &sys;
    let rules: &dyn crate::BucketConfigRules = &sys;
    let replication: &dyn crate::BucketReplicationSources = &sys;
    for error in [
        documents.get_bucket_policy(bucket).await.err().expect("storage unavailable"),
        documents.get_tagging_config(bucket).await.err().expect("storage unavailable"),
        documents.get_sse_config(bucket).await.err().expect("storage unavailable"),
        documents.get_cors_config_xml(bucket).await.err().expect("storage unavailable"),
        rules.get_object_lock_config(bucket).await.err().expect("storage unavailable"),
        rules.get_lifecycle_config(bucket).await.err().expect("storage unavailable"),
        rules.get_notification_config(bucket).await.err().expect("storage unavailable"),
        rules.get_versioning_config(bucket).await.err().expect("storage unavailable"),
        rules.get_quota_config(&context, bucket).await.err().expect("storage unavailable"),
        replication.get_replication_config(&context, bucket).await.err().expect("storage unavailable"),
        replication.get_bucket_targets_config(bucket).await.err().expect("storage unavailable"),
        replication.created_at(bucket).await.err().expect("storage unavailable"),
        replication.get_config_from_disk(&context, bucket).await.err().expect("storage unavailable"),
    ] {
        assert!(s3lite_errkit::has(&error, &PeerError::ServerNotInitialized), "{error}");
    }

    let updates: &dyn crate::BucketConfigUpdates = &sys;
    let change = BucketConfigChange::new(bucket, crate::BUCKET_NOTIFICATION_CONFIG, b"new document".to_vec());
    let (update, error) = updates.update_and_parse_metadata(&context, change).await;
    assert!(!update.changed);
    assert!(update.updated_at.is_zero());
    assert!(s3lite_errkit::has(&error.expect("storage unavailable"), &PeerError::ServerNotInitialized));
    let (cached, result) = sys.get_value(bucket);
    result.unwrap();
    assert_eq!(cached.created, created);
    assert!(cached.notification_config_xml.is_empty());
    assert_eq!(sys.count(), 1);
}

#[test]
fn bucket_encryption_document_validates_the_single_rule_without_a_kms_client() {
    let xml = br#"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#;
    let config = crate::bucket_encryption::validate_bucket_sse_config(&mut xml.as_slice()).unwrap();
    assert_eq!(config.algo().0, "AES256");
    assert!(config.key_id().is_empty());
    assert_eq!(config.xmlns, "http://s3.amazonaws.com/doc/2006-03-01/");

    let empty = br#"<ServerSideEncryptionConfiguration/>"#;
    let error = crate::bucket_encryption::validate_bucket_sse_config(&mut empty.as_slice()).unwrap_err();
    assert_eq!(error.to_string(), "only one server-side encryption rule is allowed at a time");
}

#[test]
fn sts_conditions_copy_the_first_duration_and_ignore_other_values() {
    let credentials = s3lite_auth::auth::Credentials::default();
    let mut values = s3lite_urlkit::Values::default();
    values.set("irrelevant", "ignored");
    assert!(crate::get_sts_condition_values(&values, "", &credentials).is_empty());

    values.add_entry("DurationSeconds", "900");
    values.add_entry("DurationSeconds", "1800");
    let conditions = crate::get_sts_condition_values(&values, "", &credentials);
    assert_eq!(conditions.len(), 1);
    assert_eq!(conditions["DurationSeconds"], ["900"]);
}


fn clock_free_bucket_monitor(
    sys: &crate::BucketMetadataSys,
) -> Arc<s3lite_kernel::internal::bucket::bandwidth::Monitor> {
    use s3lite_kernel::internal::bucket::bandwidth::Monitor;

    let monitor = Arc::new(Monitor {
        buckets_throttle: Default::default(),
        buckets_measurement: Default::default(),
        bucket_moving_avg_ticker: Default::default(),
        ctx: Ctx::background().to_token(),
        node_count: 1,
    });
    sys.repl.bucket_monitor.svc_set(Some(monitor.clone()));
    monitor
}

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
