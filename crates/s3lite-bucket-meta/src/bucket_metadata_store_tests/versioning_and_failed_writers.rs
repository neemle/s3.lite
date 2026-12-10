use super::*;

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
