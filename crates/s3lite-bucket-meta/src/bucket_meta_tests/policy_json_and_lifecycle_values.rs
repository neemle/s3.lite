use super::*;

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
