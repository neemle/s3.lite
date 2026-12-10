use super::*;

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
