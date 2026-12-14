use super::{Arc, HashMap, Timestamp};

mod legacy_files {
    use super::super::{Read, Store, StoreEvent};
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, new_bucket_metadata};
    use s3lite_ctx::Ctx;
    use s3lite_host_ports::HostBed;

    #[tokio::test]
    async fn the_legacy_files_are_read_one_by_one_and_what_is_not_there_is_skipped() {
        let ctx = Ctx::background();
        let mut metadata = new_bucket_metadata("b");
        let found = metadata.get_all_legacy_configs(&ctx, &Store::new(Read::Body(b"document".to_vec()))).await.unwrap();
        assert!(!found.is_empty() && found.values().all(|document| document == b"document"));
        for nothing in [Read::Missing, Read::ExistsAsDirectory] {
            assert!(metadata.get_all_legacy_configs(&ctx, &Store::new(nothing)).await.unwrap().is_empty());
        }
        let error = metadata.get_all_legacy_configs(&ctx, &Store::new(Read::Fails)).await.unwrap_err();
        assert!(error.to_string().contains("do not answer"), "{error:#}");
    }

    #[tokio::test]
    async fn the_legacy_files_are_deleted_after_the_new_document_is_saved() {
        let ctx = Ctx::background();
        let bed = HostBed::new();
        let configs = std::collections::HashMap::from([("policy.json".to_string(), b"{}".to_vec())]);
        let mut metadata = new_bucket_metadata("b");
        metadata.convert_legacy_configs(bed.ports(), &ctx, &Store::new(Read::Missing), &configs).await.unwrap();
        // a file that cannot be deleted is logged and the conversion goes on; one that is gone already is no matter
        let stuck = Store { delete_fails: true, ..Store::new(Read::Missing) };
        new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &stuck, &configs).await.unwrap();
        let gone = Store { delete_finds_nothing: true, ..Store::new(Read::Missing) };
        new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &gone, &configs).await.unwrap();
        let refused = Store { write_fails: true, ..Store::new(Read::Missing) };
        let error = new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &refused, &configs).await.unwrap_err();
        assert!(error.to_string().contains("write fails"), "{error:#}");
    }

    #[tokio::test]
    async fn rejected_metadata_put_keeps_legacy_files_and_a_successful_put_precedes_cleanup() {
        let ctx = Ctx::background();
        let bed = HostBed::new();
        let configs = std::collections::HashMap::from([
            (BUCKET_POLICY_CONFIG.to_string(), br#"{}"#.to_vec()),
            (BUCKET_QUOTA_CONFIG_FILE.to_string(), br#"{"quota":1,"quotatype":"hard"}"#.to_vec()),
        ]);

        let refused = Store { write_fails: true, ..Store::new(Read::Missing) };
        assert!(new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &refused, &configs).await.is_err());
        assert!(refused.events.lock().unwrap().is_empty(), "a rejected new metadata record must not remove source files");

        let stored = Store::new(Read::Missing);
        new_bucket_metadata("b").convert_legacy_configs(bed.ports(), &ctx, &stored, &configs).await.unwrap();
        let events = stored.events.lock().unwrap();
        assert_eq!(events.len(), 3);
        assert!(matches!(events.first(), Some(StoreEvent::Put(_))));
        assert!(events[1..].iter().all(|event| matches!(event, StoreEvent::Delete(_))));
        let deleted: std::collections::HashSet<_> = events[1..]
            .iter()
            .filter_map(|event| match event { StoreEvent::Delete(path) => Some(path.as_str()), _ => None })
            .collect();
        assert_eq!(deleted.len(), 2, "both source documents are cleaned up after the put");
    }
}

mod kms_that_fails {
    use super::super::{Read, Store};
    use s3lite_bucket_types::{bucket_targets_kms_context, encrypt_bucket_metadata, new_bucket_metadata};
    use s3lite_ctx::Ctx;
    use s3lite_host_ports::HostBed;
    use s3lite_testkit::kms_faults::{KmsFaults, faulty_kms};

    #[tokio::test]
    async fn a_kms_that_cannot_make_a_key_seals_nothing_and_leaves_the_targets_as_they_are() {
        let bed = HostBed::new();
        let (kms, faults) = faulty_kms("my-key").unwrap();
        bed.kms.svc_set(Some(kms));
        KmsFaults::set(&faults.generate_key, true);
        let sealed = encrypt_bucket_metadata(bed.ports(), bed.ports(), "b", b"document", bucket_targets_kms_context("b")).await;
        assert!(format!("{:#}", sealed.unwrap_err()).contains("kms fault"));
        let mut metadata = new_bucket_metadata("b");
        metadata.bucket_targets_config_json = b"[]".to_vec();
        assert!(metadata.targets_need_encryption(bed.ports()));
        let error = metadata.migrate_target_config(bed.ports(), &Ctx::background(), &Store::new(Read::Missing)).await.unwrap_err();
        assert!(format!("{error:#}").contains("kms fault"), "{error:#}");
        assert_eq!(metadata.bucket_targets_config_json, b"[]", "the targets stay as they were");
    }
}


const NOTIFICATION: &[u8] = br#"<NotificationConfiguration><QueueConfiguration><Id>report-events</Id>
    <Queue>arn:s3lite:sqs::1:webhook</Queue><Event>s3:ObjectCreated:Put</Event></QueueConfiguration></NotificationConfiguration>"#;
const LIFECYCLE: &[u8] = br#"<LifecycleConfiguration><Rule><ID>expire-reports</ID><Status>Enabled</Status>
    <Filter><Prefix>reports/</Prefix></Filter><Expiration><Days>7</Days></Expiration></Rule></LifecycleConfiguration>"#;
const REPLICATION: &[u8] = br#"<ReplicationConfiguration><Rule><ID>reports-replica</ID><Status>Enabled</Status><Priority>1</Priority>
    <DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><Prefix>reports/</Prefix></Filter>
    <Destination><Bucket>arn:s3lite:replication::6f1c1e5d-9a0e-4cf1-a2f7-3a63b7d6f001:dest</Bucket></Destination></Rule></ReplicationConfiguration>"#;
const TARGETS: &[u8] = br#"{"Targets":[{"sourcebucket":"reports","targetbucket":"dest","endpoint":"example.invalid","type":"replication"}]}"#;

/// A bucket that was given the four legacy documents.
fn bucket_with_legacy_documents(created: Timestamp, revised: Timestamp) -> s3lite_bucket_types::BucketMetadata {
    use s3lite_bucket_types::{BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_REPLICATION_CONFIG, BUCKET_TARGETS_FILE};

    let legacy = HashMap::from([
        (BUCKET_NOTIFICATION_CONFIG.into(), NOTIFICATION.to_vec()),
        (BUCKET_LIFECYCLE_CONFIG.into(), LIFECYCLE.to_vec()),
        (BUCKET_REPLICATION_CONFIG.into(), REPLICATION.to_vec()),
        (BUCKET_TARGETS_FILE.into(), TARGETS.to_vec()),
    ]);
    let mut metadata = s3lite_bucket_types::BucketMetadata {
        name: "reports".into(),
        created,
        lifecycle_config_updated_at: revised,
        ..Default::default()
    };
    metadata.apply_legacy_configs(&legacy);
    metadata
}

#[test]
fn legacy_documents_are_routed_to_their_current_metadata_fields() {
    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let revised = Timestamp::from_secs_nanos(1_700_000_001, 0);
    let metadata = bucket_with_legacy_documents(created, revised);
    assert_eq!(metadata.notification_config_xml, NOTIFICATION);
    assert_eq!(metadata.lifecycle_config_xml, LIFECYCLE);
    assert_eq!(metadata.replication_config_xml, REPLICATION);
    assert_eq!(metadata.bucket_targets_config_json, TARGETS);
    assert_eq!(metadata.notification_config_updated_at, created);
    assert_eq!(metadata.replication_config_updated_at, created);
    assert_eq!(metadata.lifecycle_config_updated_at, revised);
}

#[tokio::test]
async fn routed_legacy_documents_are_parsed() {
    use s3lite_host_ports::HostBed;

    let created = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let mut metadata = bucket_with_legacy_documents(created, created);
    metadata.parse_all_configs(HostBed::new().ports()).await.unwrap();
    let notification = &metadata.notification_config.unwrap().queue_list[0];
    assert_eq!(notification.common.id, "report-events");
    assert_eq!(notification.arn.string(), "arn:s3lite:sqs::1:webhook");
    assert_eq!(notification.common.events[0].string(), "s3:ObjectCreated:Put");
    let lifecycle = metadata.lifecycle_config.unwrap();
    assert!(lifecycle.rules[0].id == "expire-reports" && lifecycle.has_expiry());
    let replication = &metadata.replication_config.unwrap().rules[0];
    assert_eq!(replication.id, "reports-replica");
    assert_eq!(replication.delete_replication.status, "Disabled");
    assert_eq!(replication.source_selection_criteria.replica_modifications.status, "Enabled");
    let target = &metadata.bucket_target_config.unwrap().targets[0];
    assert_eq!((target.source_bucket.as_str(), target.target_bucket.as_str()), ("reports", "dest"));
}

#[tokio::test]
async fn an_invalid_quota_halts_document_parsing_before_replication_and_targets() {
    use s3lite_host_ports::HostBed;

    let mut metadata = s3lite_bucket_types::BucketMetadata {
        name: "reports".into(),
        versioning_config_xml: s3lite_bucket_types::ENABLED_BUCKET_VERSIONING_CONFIG.clone(),
        quota_config_json: br#"{"quota":50,"quotatype":"soft"}"#.to_vec(),
        replication_config_xml: b"<ReplicationConfiguration/>".to_vec(),
        bucket_targets_config_json: br#"{"targets":[]}"#.to_vec(),
        ..Default::default()
    };
    let bed = HostBed::new();
    let error = metadata.parse_all_configs(bed.ports()).await.unwrap_err();
    assert!(error.to_string().contains("Invalid quota config"));
    assert!(metadata.versioning());
    assert!(metadata.quota_config.is_none());
    assert!(metadata.replication_config.is_none());
    assert!(metadata.bucket_target_config.is_none());

    metadata.quota_config_json = br#"{"size":50,"quotatype":"hard"}"#.to_vec();
    metadata.parse_all_configs(bed.ports()).await.unwrap();
    assert_eq!(metadata.quota_config.unwrap().size, 50);
    assert!(metadata.replication_config.unwrap().rules.is_empty());
    assert!(metadata.bucket_target_config.unwrap().targets.is_empty());
}

#[test]
fn configuration_timestamps_preserve_nanoseconds_and_normalize_offsets() {
    let utc = s3lite_bucket_types::parse_rfc3339_nano("2025-01-02T00:00:00.123456789Z").unwrap();
    let local = s3lite_bucket_types::parse_rfc3339_nano("2025-01-02T03:30:00.123456789+03:30").unwrap();
    assert_eq!(local, utc);
    assert_eq!(utc.unix_nanos(), 1_735_776_000_123_456_789);
    assert!(s3lite_bucket_types::parse_rfc3339_nano("2025-02-30T00:00:00Z").is_err());
}


const BACKUP_TARGETS: &[u8] = br#"{"Targets":[{"sourcebucket":"reports","targetbucket":"backup","endpoint":"example.invalid","type":"replication"}]}"#;

/// Plaintext targets after their migration on a node with a key service, with that node and the store written to.
async fn migrated_targets() -> (s3lite_host_ports::HostBed, s3lite_bucket_types::BucketMetadata, super::Store) {
    use super::{Read, Store};
    use s3lite_crypto::internal::kms;

    let bed = s3lite_host_ports::HostBed::new();
    let key = std::process::id().to_le_bytes().repeat(8);
    bed.kms.svc_set(Some(Arc::from(kms::new_builtin("targets-key", &key).unwrap())));
    let mut metadata = s3lite_bucket_types::BucketMetadata {
        name: "reports".into(),
        bucket_targets_config_json: BACKUP_TARGETS.to_vec(),
        ..Default::default()
    };
    let store = Store::new(Read::Missing);
    metadata.migrate_target_config(bed.ports(), &s3lite_ctx::Ctx::background(), &store).await.unwrap();
    (bed, metadata, store)
}

#[tokio::test]
async fn stored_target_configs_migrate_to_encryption() {
    let (bed, metadata, store) = migrated_targets().await;
    assert_ne!(metadata.bucket_targets_config_json, BACKUP_TARGETS);
    assert_eq!(store.puts.lock().unwrap().len(), 1);
    assert!(!metadata.targets_need_encryption(bed.ports()));
    assert_eq!(metadata.bucket_target_config.as_ref().unwrap().targets[0].target_bucket, "backup");
}

#[tokio::test]
async fn sealed_targets_are_refused_without_the_key_or_for_another_bucket() {
    use s3lite_bucket_types::parse_bucket_target_config;

    let (bed, metadata, _) = migrated_targets().await;
    let sealed = &metadata.bucket_targets_config_json;
    let meta = &metadata.bucket_targets_config_meta_json;
    let without_key = s3lite_host_ports::HostBed::new();
    assert!(parse_bucket_target_config(without_key.ports(), "reports", sealed, meta).await.is_err());
    assert!(parse_bucket_target_config(bed.ports(), "another-bucket", sealed, meta).await.is_err());
}

#[tokio::test]
async fn metadata_migrates_the_legacy_lock_flag_and_rewrites_legacy_sse_xml() {
    use super::{Read, Store};
    use s3lite_ctx::Ctx;
    use s3lite_host_ports::HostBed;

    let mut metadata = s3lite_bucket_types::BucketMetadata {
        name: "legacy-reports".into(),
        lock_enabled: true,
        encryption_config_xml: br#"<BucketSSEConfig><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></BucketSSEConfig>"#.to_vec(),
        ..Default::default()
    };
    let store = Store::new(Read::Missing);
    let legacy = metadata
        .get_all_legacy_configs(&Ctx::background(), &store)
        .await
        .unwrap();
    assert!(!metadata.lock_enabled);
    assert!(legacy.contains_key(s3lite_bucket_types::OBJECT_LOCK_CONFIG));
    metadata.apply_legacy_configs(&legacy);
    metadata.parse_all_configs(HostBed::new().ports()).await.unwrap();
    assert!(metadata.object_locking());
    assert!(metadata.versioning_config.as_ref().unwrap().enabled());
    assert!(
        metadata
            .encryption_config_xml
            .starts_with(b"<ServerSideEncryptionConfiguration")
    );
}
