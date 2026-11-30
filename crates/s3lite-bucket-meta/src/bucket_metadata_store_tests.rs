mod object_store;
mod targets;

use crate::{
    AppState, BUCKET_LIFECYCLE_CONFIG, BUCKET_TAGGING_CONFIG, BucketConfigChange, BucketMetadata, BucketMetadataError,
    BucketMetadataSys, new_bucket_metadata_sys,
};
use anyhow::Result;
use async_trait::async_trait;
use object_store::MetadataStore;
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{DataUsageInfo, StorageError};
use std::sync::Arc;
use tokio::sync::Notify;

fn sys_with_store(store: Arc<MetadataStore>) -> BucketMetadataSys {
    let app = Box::leak(Box::new(AppState::new()));
    app.infra.objects.svc_set(Some(store));
    app.notify.notification_sys.svc_set(Some(Arc::new(crate::NoPeers)));
    new_bucket_metadata_sys(app)
}

#[tokio::test]
async fn put_encryption_rejects_an_unusable_kms_id_and_stored_configs_still_load() {
    use crate::bucket_encryption::validate_bucket_sse_config;

    let document = |id: &str| {
        format!("<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>{id}</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>")
    };
    let stored = document("archive&#10;key");
    for id in ["archive&#10;key", "archivé", "arn:aws:kms:", "arn:aws:kms: archive-key"] {
        let invalid = document(id);
        // The PUT handler returns this validation diagnostic in MalformedXML.
        let error = validate_bucket_sse_config(&mut invalid.as_bytes()).unwrap_err();
        assert_eq!(error.to_string(), "MasterKeyID contains unsupported characters");
    }
    let valid = document("arn:aws:kms:archive-key");
    assert_eq!(validate_bucket_sse_config(&mut valid.as_bytes()).unwrap().key_id(), "archive-key");

    let bucket = "stored-encryption";
    let timestamp = Timestamp::from_secs_nanos(1_700_000_000, 123);
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: timestamp,
            encryption_config_xml: stored.into_bytes(),
            encryption_config_updated_at: timestamp,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let (loaded, at) = sys.get_sse_config(bucket).await.unwrap();
    assert_eq!(loaded.key_id(), "archive\nkey");
    assert_eq!(at, timestamp);
    assert_eq!(*store.events.lock().unwrap(), ["read"]);
}

#[tokio::test]
async fn a_disk_read_caches_the_parsed_document_and_later_reads_use_the_cache() {
    let bucket = "document-cache";
    let timestamp = Timestamp::from_secs_nanos(1_700_000_100, 0);
    let cors = br#"<CORSConfiguration><CORSRule><AllowedOrigin>https://example.test</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>"#.to_vec();
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: timestamp,
            cors_config_xml: cors.clone(),
            cors_config_updated_at: timestamp,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let (loaded, reloaded) = sys.present_config(&Ctx::background(), bucket).await.unwrap();
    assert!(reloaded);
    assert_eq!(loaded.name, bucket);
    assert_eq!(loaded.created, timestamp);
    assert_eq!(sys.get_cors_config_xml(bucket).await.unwrap(), (cors, timestamp));
    assert_eq!(sys.created_at(bucket).await.unwrap(), timestamp);
    assert_eq!(*store.events.lock().unwrap(), ["read"]);
}

#[tokio::test]
async fn a_failed_disk_read_reports_startup_state_until_initialization_completes() {
    let bucket = "loading-failed";
    let store = Arc::new(MetadataStore::new(bucket, BucketMetadata::default()));
    *store.bytes.lock().unwrap() = None;
    let sys = sys_with_store(store.clone());
    let ctx = Ctx::background();
    let (metadata, reloaded, result) = sys.get_config(&ctx, bucket).await;
    assert_eq!(metadata.name, bucket);
    assert!(!reloaded);
    assert!(s3lite_errkit::has(
        &result.unwrap_err(),
        &BucketMetadataError::BucketMetadataNotInitialized
    ));
    sys.rw_mutex.write().initialized = true;
    let (_, reloaded, result) = sys.get_config(&ctx, bucket).await;
    assert!(!reloaded);
    assert!(s3lite_errkit::has(
        &result.unwrap_err(),
        &StorageError::DiskAccessDenied
    ));
    assert_eq!(sys.count(), 0);
    assert_eq!(*store.events.lock().unwrap(), ["read", "read"]);
}

#[tokio::test]
async fn a_cache_miss_cannot_overwrite_a_publication_that_arrives_during_the_disk_read() {
    let bucket = "concurrent-publication";
    let mut store = MetadataStore::new(
        bucket,
        BucketMetadata {
            created: Timestamp::from_secs_nanos(1_700_000_000, 0),
            ..Default::default()
        },
    );
    let gate = Arc::new(Notify::new());
    store.read_gate = Some(gate.clone());
    let store = Arc::new(store);
    let sys = sys_with_store(store.clone());
    let ctx = Ctx::background();
    let created = Timestamp::from_secs_nanos(1_700_000_001, 0);
    let (loaded, ()) = tokio::join!(sys.present_config(&ctx, bucket), async {
        store.reading.notified().await;
        sys.set(
            bucket,
            BucketMetadata {
                name: bucket.into(),
                created,
                ..Default::default()
            },
        );
        gate.notify_one();
    });
    let (metadata, reloaded) = loaded.unwrap();
    assert!(!reloaded);
    assert_eq!(metadata.created, created);
    assert_eq!(sys.get_value(bucket).0.created, created);
    assert_eq!(*store.events.lock().unwrap(), ["read"]);
}

#[tokio::test]
async fn an_event_predating_bucket_creation_releases_the_lock_without_overwriting_metadata() {
    let bucket = "recreated-bucket";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let existing =
        br#"<Tagging><TagSet><Tag><Key>origin</Key><Value>current</Value></Tag></TagSet></Tagging>"#.to_vec();
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created,
            tagging_config_xml: existing.clone(),
            tagging_config_updated_at: created,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let old = br#"<Tagging><TagSet><Tag><Key>origin</Key><Value>previous</Value></Tag></TagSet></Tagging>"#.to_vec();
    let mut change = BucketConfigChange::new(bucket, BUCKET_TAGGING_CONFIG, old);
    change.source_time = Some(Timestamp::from_secs_nanos(1_699_999_999, 0));
    let (update, error) = sys.update_and_parse_metadata(&Ctx::background(), change).await;
    assert!(error.is_none());
    assert!(!update.changed);
    assert_eq!(*store.events.lock().unwrap(), ["lock", "read", "unlock"]);
    let disk = sys.get_config_from_disk(&Ctx::background(), bucket).await.unwrap();
    assert_eq!(disk.tagging_config_xml, existing);
}

#[tokio::test]
async fn deleting_a_transition_only_lifecycle_document_clears_it_under_the_metadata_lock() {
    let bucket = "transition-only";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let lifecycle = br#"<LifecycleConfiguration><Rule><ID>transition</ID><Status>Enabled</Status><Transition><Days>1</Days><StorageClass>archive</StorageClass></Transition></Rule></LifecycleConfiguration>"#.to_vec();
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created,
            lifecycle_config_xml: lifecycle,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let at = sys
        .delete(&Ctx::background(), bucket, BUCKET_LIFECYCLE_CONFIG)
        .await
        .unwrap();
    let (resident, ok) = sys.get_value(bucket);
    ok.unwrap();
    assert!(resident.lifecycle_config_xml.is_empty());
    assert_eq!(resident.lifecycle_config_updated_at, at);
    assert_eq!(
        *store.events.lock().unwrap(),
        ["lock", "read", "get_bucket_info", "write", "unlock"]
    );
    let disk = sys.get_config_from_disk(&Ctx::background(), bucket).await.unwrap();
    assert!(disk.lifecycle_config_xml.is_empty());
    assert_eq!(disk.lifecycle_config_updated_at, at);
}

#[tokio::test(start_paused = true)]
async fn startup_loads_disk_metadata_and_publishes_it_to_both_registries() {
    use s3lite_types::cmd::PoolEndpoints;

    let bucket = "bucket-at-startup";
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
    let registries = targets::install(&sys);
    let ctx = Ctx::background();
    let port: Arc<dyn crate::BucketMetadataRegistry> = sys.clone();
    assert!(port.clone().initialize(&ctx, vec![], None).await.is_err());
    assert!(!sys.initialized());
    sys.rw_mutex.write().note_load_failure(bucket);

    let mut buckets: Vec<_> = (1..=10).map(|index| format!("offline-bucket-{index}")).collect();
    buckets.insert(0, bucket.into());
    port.initialize(&ctx, buckets, Some(store.clone())).await.unwrap();

    assert!(sys.initialized());
    assert_eq!(sys.get_value(bucket).0.created, created);
    let state = sys.rw_mutex.read();
    assert!(!state.load_failed.contains_key(bucket));
    assert!(state.load_failed.contains_key("offline-bucket-10"));
    assert_eq!(state.load_failed.len(), 10);
    assert_eq!(*registries.notifications.lock().unwrap(), [created]);
    assert_eq!(*registries.replications.lock().unwrap(), [created]);
    let calls = store.events.lock().unwrap();
    assert_eq!(calls.iter().filter(|&&call| call == "heal_bucket").count(), 11);
    assert_eq!(calls.iter().filter(|&&call| call == "read").count(), 11);
}

#[tokio::test]
async fn refresh_publishes_newer_disk_data_once_and_preserves_resident_data_on_io_failure() {
    let bucket = "refresh-bucket";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let updated = Timestamp::from_secs_nanos(1_700_000_005, 0);
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created,
            policy_config_updated_at: updated,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let registries = targets::install(&sys);
    sys.set(
        bucket,
        BucketMetadata {
            name: bucket.into(),
            created,
            ..Default::default()
        },
    );
    let obj_api: Arc<dyn ObjectLayer> = store.clone();
    let ctx = Ctx::background();

    sys.refresh_bucket(&ctx, &obj_api, bucket).await;
    sys.refresh_bucket(&ctx, &obj_api, bucket).await;
    *store.bytes.lock().unwrap() = None;
    sys.refresh_bucket(&ctx, &obj_api, bucket).await;

    assert_eq!(sys.get_value(bucket).0.policy_config_updated_at, updated);
    assert!(!sys.rw_mutex.read().load_failed.contains_key(bucket));
    assert_eq!(*registries.notifications.lock().unwrap(), [updated]);
    assert_eq!(*registries.replications.lock().unwrap(), [updated]);
    assert_eq!(*store.events.lock().unwrap(), ["read", "read", "read"]);
}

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

#[tokio::test]
async fn typed_readers_preserve_document_timestamps_and_distinguish_absent_documents() {
    use crate::{BucketConfigDocuments, BucketConfigRules, BucketReplicationSources};

    let bucket = "configured-bucket";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let store = Arc::new(MetadataStore::new(bucket, BucketMetadata {
        created: at,
        policy_config_json: br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":"*","Action":"s3:GetObject","Resource":"arn:aws:s3:::configured-bucket/*"}]}"#.to_vec(),
        tagging_config_xml: br#"<Tagging><TagSet><Tag><Key>color</Key><Value>blue</Value></Tag></TagSet></Tagging>"#.to_vec(),
        encryption_config_xml: br#"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#.to_vec(),
        object_lock_config_xml: br#"<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>"#.to_vec(),
        lifecycle_config_xml: br#"<LifecycleConfiguration><Rule><ID>expiry</ID><Status>Enabled</Status><Expiration><Days>2</Days></Expiration></Rule></LifecycleConfiguration>"#.to_vec(),
        ..Default::default()
    }));
    let sys = Arc::new(sys_with_store(store.clone()));
    let docs: &dyn BucketConfigDocuments = sys.as_ref();
    let rules: &dyn BucketConfigRules = sys.as_ref();
    let sources: &dyn BucketReplicationSources = sys.as_ref();
    let ctx = Ctx::background();
    let registries = targets::install(&sys);
    assert!(
        sources
            .get_bucket_targets_config(bucket)
            .await
            .unwrap()
            .targets
            .is_empty()
    );
    assert_eq!(*registries.replications.lock().unwrap(), [at]);
    assert_eq!(docs.get_bucket_policy(bucket).await.unwrap().1, at);
    assert_eq!(docs.get_tagging_config(bucket).await.unwrap().1, at);
    assert_eq!(docs.get_sse_config(bucket).await.unwrap().0.algo().0, "AES256");
    assert!(rules.get_object_lock_config(bucket).await.unwrap().0.enabled());
    assert_eq!(
        rules.get_lifecycle_config(bucket).await.unwrap().0.rules[0].id,
        "expiry"
    );
    assert!(
        sources
            .get_bucket_targets_config(bucket)
            .await
            .unwrap()
            .targets
            .is_empty()
    );
    assert_eq!(*registries.replications.lock().unwrap(), [at]);
    assert!(sources.get_replication_config(&ctx, bucket).await.is_err());

    let slot = &sys.app.buckets.bucket_metadata_sys;
    slot.svc_set(Some(sys.clone()));
    let lock = crate::new_bucket_object_lock_sys_over(slot);
    assert!(lock.get_value(bucket).await.unwrap().lock_enabled);
    let encryption = crate::new_bucket_sse_config_sys(slot);
    assert_eq!(encryption.get_value(bucket).await.unwrap().unwrap().algo().0, "AES256");
    let policy = crate::new_policy_sys_over(slot);
    let policy: &dyn crate::BucketPolicyQueries = &policy;
    let mut args = s3lite_policy::domain::policy::BucketPolicyArgs {
        bucket_name: bucket.into(),
        action: s3lite_policy::domain::policy::GET_OBJECT_ACTION,
        object_name: "published.txt".into(),
        ..Default::default()
    };
    assert!(policy.is_allowed(args.clone()).await);

    let empty = "unconfigured-bucket";
    sys.set(
        empty,
        BucketMetadata {
            name: empty.into(),
            ..Default::default()
        },
    );
    assert!(docs.get_bucket_policy(empty).await.is_err());
    assert!(docs.get_tagging_config(empty).await.is_err());
    assert!(docs.get_sse_config(empty).await.is_err());
    assert!(docs.get_cors_config_xml(empty).await.is_err());
    assert!(!lock.get_value(empty).await.unwrap().lock_enabled);
    assert!(rules.get_lifecycle_config(empty).await.is_err());
    assert!(rules.get_notification_config(empty).await.unwrap().is_none());
    assert!(rules.get_versioning_config(empty).await.unwrap().0.is_none());
    args.bucket_name = empty.into();
    assert!(!policy.is_allowed(args.clone()).await);
    args.is_owner = true;
    assert!(policy.is_allowed(args.clone()).await);
    args.bucket_name = "offline-bucket".into();
    args.is_owner = false;
    assert!(!policy.is_allowed(args).await);
    assert!(lock.get_value("offline-bucket").await.is_err());
}

#[tokio::test]
async fn removing_expiry_persists_the_remaining_transition_rules() {
    use crate::BucketConfigUpdates;

    let bucket = "merged-lifecycle";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let at = Timestamp::from_secs_nanos(1_700_000_010, 0);
    let xml = br#"<LifecycleConfiguration><Rule><ID>retire</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>30</Days></Expiration></Rule><Rule><ID>archive</ID><Status>Enabled</Status><Filter><Prefix>archive/</Prefix></Filter><Transition><Days>10</Days><StorageClass>cold</StorageClass></Transition></Rule></LifecycleConfiguration>"#.to_vec();
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created,
            lifecycle_config_xml: xml,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let writer: &dyn BucketConfigUpdates = &sys;
    writer
        .update_expiry_lc_config(&Ctx::background(), bucket, None, at)
        .await
        .unwrap();
    let lifecycle = sys.get_lifecycle_config(bucket).await.unwrap().0;
    assert_eq!(lifecycle.expiry_updated_at, Some(at));
    assert_eq!(lifecycle.rules.len(), 1);
    assert_eq!(lifecycle.rules[0].id, "archive");
    assert_eq!(
        *store.events.lock().unwrap(),
        ["lock", "read", "get_bucket_info", "write", "unlock"]
    );
}

#[tokio::test]
async fn published_configuration_is_rechecked_against_physical_bucket_deletion() {
    use crate::{BucketMetadataRefresh, BucketMetadataRegistry, BucketMetadataStore};
    use std::sync::atomic::Ordering;

    let bucket = "removed-bucket";
    let store = Arc::new(MetadataStore::new(bucket, BucketMetadata::default()));
    let sys = Arc::new(sys_with_store(store.clone()));
    let ctx = Ctx::background();
    let port: &dyn BucketMetadataStore = sys.as_ref();
    let lifecycle: &dyn BucketMetadataRefresh = sys.as_ref();
    let registry: &dyn BucketMetadataRegistry = sys.as_ref();
    assert!(!registry.initialized());
    port.set(
        bucket,
        BucketMetadata {
            name: bucket.into(),
            ..Default::default()
        },
    );
    let mut metadata = port.get_value(bucket).0;
    let obj_api: Arc<dyn ObjectLayer> = store.clone();
    store.missing_bucket.store(true, Ordering::Relaxed);
    assert!(port.save_metadata(&ctx, &obj_api, &mut metadata).await.is_err());
    assert_eq!(*store.events.lock().unwrap(), ["get_bucket_info"]);
    assert_eq!(registry.count(), 1);
    lifecycle.reset();
    assert_eq!(registry.count(), 0);
    assert!(port.get_value(bucket).1.is_err());
    assert!(sys.object_layer_for(sys.sys.meta()).err().is_some());
}

#[tokio::test]
async fn unreadable_legacy_cors_is_reported_alongside_the_other_cached_documents() {
    use crate::BucketConfigDocuments;

    let bucket = "legacy-cors";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let cors = br#"<CORSConfiguration><CORSRule><AllowedOrigin>*</AllowedOrigin><AllowedMethod>TRACE</AllowedMethod></CORSRule></CORSConfiguration>"#;
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: at,
            cors_config_xml: cors.to_vec(),
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let docs: &dyn BucketConfigDocuments = &sys;
    let error = docs.get_cors_config_xml(bucket).await.unwrap_err();
    assert_eq!(
        docs.get_resident_cors_config(bucket).unwrap_err().to_string(),
        error.to_string()
    );
    assert_eq!(sys.created_at(bucket).await.unwrap(), at);
    assert_eq!(*store.events.lock().unwrap(), ["read"]);
    let (system, found) = sys.get_value(sys.sys.meta());
    assert!(found.is_err());
    assert_eq!(system.name, sys.sys.meta());
}

#[tokio::test]
async fn reloaded_replication_config_publishes_targets_only_on_the_first_read() {
    let bucket = "replicated-bucket";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let replication = br#"<ReplicationConfiguration><Rule><ID>public-replica</ID><Status>Enabled</Status><Priority>1</Priority><Filter><Prefix>public/</Prefix></Filter><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Destination><Bucket>arn:aws:s3:::replica</Bucket></Destination></Rule></ReplicationConfiguration>"#.to_vec();
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: at,
            replication_config_xml: replication,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let registries = targets::install(&sys);
    let ctx = Ctx::background();
    for _ in 0..2 {
        let (rule, updated) = sys.get_replication_config(&ctx, bucket).await.unwrap();
        assert_eq!(rule.rules[0].id, "public-replica");
        assert_eq!(updated, at);
    }
    assert_eq!(*registries.replications.lock().unwrap(), [at]);
    assert_eq!(*store.events.lock().unwrap(), ["read"]);
}

#[tokio::test]
async fn legacy_zero_time_is_replaced_by_local_time_and_update_only_documents_cannot_be_deleted() {
    let bucket = "replication-order";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: at,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let tags = br#"<Tagging><TagSet><Tag><Key>replicated</Key><Value>yes</Value></Tag></TagSet></Tagging>"#.to_vec();
    let mut change = BucketConfigChange::new(bucket, BUCKET_TAGGING_CONFIG, tags.clone());
    change.source_time = Some(Timestamp::default());
    let ctx = Ctx::background();
    let (updated, error) = sys.update_and_parse_metadata(&ctx, change).await;
    assert!(error.is_none());
    assert!(updated.changed);
    assert!(updated.updated_at > at);
    assert_eq!(sys.get_value(bucket).0.tagging_config_xml, tags);
    assert_eq!(
        *store.events.lock().unwrap(),
        ["lock", "read", "get_bucket_info", "write", "unlock"]
    );

    assert!(
        sys.delete(&ctx, bucket, crate::BUCKET_VERSIONING_CONFIG)
            .await
            .unwrap()
            .is_zero()
    );
    assert_eq!(
        store.events.lock().unwrap().len(),
        5,
        "ignored delete does not lock or write"
    );
    let xml = br#"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"#.to_vec();
    let updated = sys
        .update(&ctx, bucket, crate::BUCKET_VERSIONING_CONFIG, xml.clone())
        .await
        .unwrap();
    assert!(updated > at);
    assert_eq!(sys.get_value(bucket).0.versioning_config_xml, xml);
}

#[tokio::test]
async fn versioning_defaults_for_buckets_without_a_document_and_reports_backend_failure() {
    use futures::FutureExt;

    let bucket = "no-versioning";
    let at = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: at,
            ..Default::default()
        },
    ));
    let sys = Arc::new(sys_with_store(store));
    let slot = &sys.app.buckets.bucket_metadata_sys;
    slot.svc_set(Some(sys.clone()));
    let versioning = crate::new_bucket_versioning_sys_over(slot, sys.host);
    assert!(!versioning.enabled(bucket).await);
    assert!(!versioning.suspended(bucket).await);
    assert!(!versioning.prefix_enabled(bucket, "prefix").await);

    let failed = std::panic::AssertUnwindSafe(versioning.enabled("lost-versioning"))
        .catch_unwind()
        .await;
    assert!(failed.is_err());
}

#[tokio::test]
async fn target_metadata_is_preserved_when_the_key_service_is_unavailable() {
    use crate::internal::kms;
    use std::collections::HashMap;

    struct KeyServiceOffline;

    #[async_trait]
    impl kms::Conn for KeyServiceOffline {
        async fn version(&self) -> Result<String> {
            panic!("unexpected key service version");
        }
        async fn ap_is(&self) -> Result<Vec<admin_types::KMSAPI>> {
            panic!("unexpected key service API list");
        }
        async fn status(&self) -> Result<HashMap<String, admin_types::ItemState>> {
            panic!("unexpected key service status");
        }
        async fn create_key(&self, _: &kms::CreateKeyRequest) -> Result<()> {
            panic!("unexpected key creation");
        }
        async fn list_keys(&self, _: &kms::ListRequest) -> Result<(Vec<admin_types::KMSKeyInfo>, String)> {
            panic!("unexpected key listing");
        }
        async fn generate_key(&self, request: &kms::GenerateKeyRequest) -> Result<kms::DEK> {
            assert_eq!(request.name, "target-key");
            Err(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "key service offline").into())
        }
        async fn decrypt(&self, _: &kms::DecryptRequest) -> Result<Vec<u8>> {
            panic!("unexpected key decryption");
        }
        async fn mac(&self, _: &kms::MACRequest) -> Result<Vec<u8>> {
            panic!("unexpected key MAC");
        }
    }

    let bucket = "target-bucket";
    let timestamp = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let body = br#"{"targets":[]}"#;
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created: timestamp,
            ..Default::default()
        },
    ));
    let sys = sys_with_store(store.clone());
    let mut metadata = BucketMetadata {
        name: bucket.into(),
        ..Default::default()
    };
    sys.encrypt_bucket_targets(&mut metadata, body, timestamp)
        .await
        .unwrap();
    assert_eq!(metadata.bucket_targets_config_json, body);
    assert!(metadata.bucket_targets_config_meta_json.is_empty());
    assert_eq!(metadata.bucket_targets_config_updated_at, timestamp);

    let mut kms = kms::new_builtin("target-key", &[15; 32]).unwrap();
    kms.conn = Box::new(KeyServiceOffline);
    sys.app.cells.cfg.kms.svc_set(Some(Arc::from(kms)));
    let written_at = Timestamp::from_secs_nanos(1_700_000_001, 0);
    let error = sys
        .encrypt_bucket_targets(&mut metadata, b"", written_at)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("key service offline"));
    assert_eq!(metadata.bucket_targets_config_json, body);
    assert_eq!(metadata.bucket_targets_config_updated_at, timestamp);

    let error = sys
        .update(&Ctx::background(), bucket, crate::BUCKET_TARGETS_FILE, body.to_vec())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("key service offline"));
    assert_eq!(*store.events.lock().unwrap(), ["lock", "read", "unlock"]);
    assert!(sys.get_value(bucket).1.is_err());
}

#[tokio::test]
async fn metadata_writers_release_the_lock_on_read_parse_and_write_failures() {
    use std::sync::atomic::Ordering;

    let bucket = "failed-update";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let baseline = BucketMetadata {
        created,
        ..Default::default()
    };
    let store = Arc::new(MetadataStore::new(bucket, baseline.clone()));
    let sys = sys_with_store(store.clone());
    let ctx = Ctx::background();
    let data = br#"<Tagging><TagSet><Tag><Key>team</Key><Value>storage</Value></Tag></TagSet></Tagging>"#;

    store.lock_fails.store(true, Ordering::Relaxed);
    let error = sys
        .update(&ctx, bucket, BUCKET_TAGGING_CONFIG, data.to_vec())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::OperationTimedOut>(&error).is_some());
    assert_eq!(std::mem::take(&mut *store.events.lock().unwrap()), ["lock"]);
    let error = sys
        .update_expiry_lc_config(&ctx, bucket, None, created)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::find::<_, s3lite_types::cmd::OperationTimedOut>(&error).is_some());
    assert_eq!(std::mem::take(&mut *store.events.lock().unwrap()), ["lock"]);
    store.lock_fails.store(false, Ordering::Relaxed);

    let original = store.bytes.lock().unwrap().take();
    let error = sys
        .update(&ctx, bucket, BUCKET_TAGGING_CONFIG, data.to_vec())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied));
    assert_eq!(
        std::mem::take(&mut *store.events.lock().unwrap()),
        ["lock", "read", "unlock"]
    );
    let error = sys
        .update_expiry_lc_config(&ctx, bucket, None, created)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied));
    assert_eq!(
        std::mem::take(&mut *store.events.lock().unwrap()),
        ["lock", "read", "unlock"]
    );
    *store.bytes.lock().unwrap() = original.clone();

    assert!(
        sys.update(&ctx, bucket, BUCKET_TAGGING_CONFIG, b"<Tagging".to_vec())
            .await
            .is_err()
    );
    assert_eq!(
        std::mem::take(&mut *store.events.lock().unwrap()),
        ["lock", "read", "unlock"]
    );
    assert!(
        sys.update_expiry_lc_config(&ctx, bucket, Some("!invalid-base64!"), created)
            .await
            .is_err()
    );
    assert_eq!(
        std::mem::take(&mut *store.events.lock().unwrap()),
        ["lock", "read", "unlock"]
    );

    store.write_fails.store(true, Ordering::Relaxed);
    let error = sys
        .update(&ctx, bucket, BUCKET_TAGGING_CONFIG, data.to_vec())
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied));
    assert_eq!(
        std::mem::take(&mut *store.events.lock().unwrap()),
        ["lock", "read", "get_bucket_info", "write", "unlock"]
    );
    let error = sys
        .update_expiry_lc_config(&ctx, bucket, None, created)
        .await
        .unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::DiskAccessDenied));
    assert_eq!(
        std::mem::take(&mut *store.events.lock().unwrap()),
        ["lock", "read", "get_bucket_info", "write", "unlock"]
    );

    assert_eq!(*store.bytes.lock().unwrap(), original);
    assert!(sys.get_value(bucket).1.is_err());
}

#[tokio::test]
async fn deleting_a_damaged_lifecycle_document_keeps_the_original_bytes() {
    let bucket = "damaged-lifecycle";
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let store = Arc::new(MetadataStore::new(
        bucket,
        BucketMetadata {
            created,
            lifecycle_config_xml: b"<LifecycleConfiguration".to_vec(),
            ..Default::default()
        },
    ));
    let original = store.bytes.lock().unwrap().clone();
    let sys = sys_with_store(store.clone());
    assert!(
        sys.delete(&Ctx::background(), bucket, BUCKET_LIFECYCLE_CONFIG)
            .await
            .is_err()
    );
    assert_eq!(*store.events.lock().unwrap(), ["lock", "read", "unlock"]);
    assert_eq!(*store.bytes.lock().unwrap(), original);
    assert!(sys.get_value(bucket).1.is_err());
}
