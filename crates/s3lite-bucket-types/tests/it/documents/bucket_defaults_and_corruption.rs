use super::{Arc, Ctx, HashMap, Read, Store, Timestamp, apply_bucket_config, bucket_config_payload};

#[test]
fn bucket_defaults_and_old_replication_inputs_preserve_the_known_state() {
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BucketConfigFile};

    let mut metadata = s3lite_bucket_types::new_bucket_metadata("photos");
    metadata.created = Timestamp::default();
    metadata.set_created_at(Timestamp::default());
    assert!(!metadata.created.is_zero());
    let created = metadata.created;
    let old_stamp = created - std::time::Duration::from_secs(1);
    let policy = BucketConfigFile {
        bucket: "photos",
        file: BUCKET_POLICY_CONFIG,
        lock_enabled: false,
    };
    let quota = BucketConfigFile {
        file: BUCKET_QUOTA_CONFIG_FILE,
        ..policy
    };
    let blank = br#"{"Version":"2012-10-17","Statement":[]}"#;
    let (document, key) = s3lite_bucket_types::bucket_config_payload("photos", BUCKET_POLICY_CONFIG, blank.to_vec(), false).unwrap();
    assert!(document.is_empty() && key.is_empty());
    let fifo = s3lite_bucket_types::bucket_config_payload(
        "photos",
        BUCKET_QUOTA_CONFIG_FILE,
        br#"{"quotatype":"fifo","quota":42}"#.to_vec(),
        false,
    )
    .unwrap_err();
    assert!(fifo.to_string().contains("fifo"));
    let baseline = s3lite_bucket_types::new_bucket_config_state(policy, Vec::new(), Timestamp::default(), created).unwrap();
    assert_eq!(baseline.at, created);
    assert!(!baseline.candidate());
    let invalid = s3lite_bucket_types::new_bucket_config_state(quota, Vec::new(), old_stamp, created).unwrap();
    assert!(!invalid.candidate());
    assert!(baseline.ordering(&invalid).is_gt());
    assert!(!apply_bucket_config(&mut metadata, s3lite_bucket_types::BUCKET_VERSIONING_CONFIG, Vec::new(), created).unwrap());
    let legacy = s3lite_bucket_types::new_bucket_config_state(quota, Vec::new(), old_stamp, Timestamp::zero()).unwrap();
    assert!(!legacy.valid);
    assert!(!legacy.candidate());
    let absent = s3lite_bucket_types::new_bucket_config_state(
        BucketConfigFile {
            file: s3lite_bucket_types::BUCKET_VERSIONING_CONFIG,
            ..quota
        },
        Vec::new(),
        created + std::time::Duration::from_secs(1),
        created,
    )
    .unwrap();
    assert!(absent.valid);
    assert!(!absent.real);
    assert!(!absent.candidate());
    assert!(absent.ordering(&baseline).is_eq());

    let versioning = br#"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"#;
    assert!(
        apply_bucket_config(
            &mut metadata,
            s3lite_bucket_types::BUCKET_VERSIONING_CONFIG,
            versioning,
            created + std::time::Duration::from_secs(1)
        )
        .unwrap()
    );
    assert_eq!(metadata.versioning_config_xml, versioning);

    let lifecycle = br#"<LifecycleConfiguration><Rule><ID>retire</ID><Status>Enabled</Status><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#.to_vec();
    assert_eq!(
        bucket_config_payload("photos", s3lite_bucket_types::BUCKET_LIFECYCLE_CONFIG, lifecycle.clone(), false).unwrap(),
        (lifecycle.clone(), lifecycle)
    );
    assert!(bucket_config_payload("photos", BUCKET_POLICY_CONFIG, b"{invalid".to_vec(), false).is_err());
    let newer = created + std::time::Duration::from_secs(2);
    let tagging = br#"<Tagging><TagSet><Tag><Key>color</Key><Value>blue</Value></Tag></TagSet></Tagging>"#.to_vec();
    metadata.created = old_stamp;
    metadata.tagging_config_updated_at = newer;
    assert!(!apply_bucket_config(&mut metadata, s3lite_bucket_types::BUCKET_TAGGING_CONFIG, tagging, created).unwrap());
}

#[tokio::test]
async fn corrupted_documents_stop_before_persistence_and_keep_trailing_configs_unparsed() {
    use s3lite_host_ports::HostBed;

    let bed = HostBed::new();
    let ctx = Ctx::background();
    let store = Store::new(Read::Missing);
    let malformed = b"<broken".to_vec();
    for (file, mut metadata) in [
        (
            "policy",
            s3lite_bucket_types::BucketMetadata {
                policy_config_json: b"{broken".to_vec(),
                ..Default::default()
            },
        ),
        (
            "notification",
            s3lite_bucket_types::BucketMetadata {
                notification_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "lifecycle",
            s3lite_bucket_types::BucketMetadata {
                lifecycle_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "encryption",
            s3lite_bucket_types::BucketMetadata {
                encryption_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "tags",
            s3lite_bucket_types::BucketMetadata {
                tagging_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "object lock",
            s3lite_bucket_types::BucketMetadata {
                object_lock_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "versioning",
            s3lite_bucket_types::BucketMetadata {
                versioning_config_xml: malformed.clone(),
                ..Default::default()
            },
        ),
        (
            "replication",
            s3lite_bucket_types::BucketMetadata {
                replication_config_xml: malformed,
                ..Default::default()
            },
        ),
    ] {
        metadata.name = "corrupted-bucket".into();
        assert!(metadata.save(bed.ports(), &ctx, &store).await.is_err(), "{file}");
        assert!(metadata.bucket_target_config.is_none(), "{file}");
    }
    assert!(store.puts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn legacy_policy_lock_tag_and_encryption_files_map_to_their_own_fields() {
    use s3lite_host_ports::HostBed;

    let policy = br#"{"Version":"2012-10-17","Statement":[]}"#.to_vec();
    let tags = br#"<Tagging><TagSet><Tag><Key>tier</Key><Value>archived</Value></Tag></TagSet></Tagging>"#.to_vec();
    let sse = br#"<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>"#.to_vec();
    let path = s3lite_bucket_types::LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE;
    let mut configs = HashMap::from([
        (s3lite_bucket_types::BUCKET_POLICY_CONFIG.into(), policy.clone()),
        (s3lite_bucket_types::BUCKET_TAGGING_CONFIG.into(), tags.clone()),
        (s3lite_bucket_types::BUCKET_SSE_CONFIG.into(), sse.clone()),
        (path.into(), b"invalid".to_vec()),
    ]);
    let mut metadata = s3lite_bucket_types::new_bucket_metadata("archive");
    metadata.apply_legacy_configs(&configs);
    assert_eq!(metadata.policy_config_json, policy);
    assert_eq!(metadata.tagging_config_xml, tags);
    assert!(metadata.object_lock_config_xml.is_empty());
    configs.insert(
        path.into(),
        s3lite_bucket_types::LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG.as_bytes().to_vec(),
    );
    metadata.apply_legacy_configs(&configs);
    assert!(!metadata.object_lock_config_xml.is_empty());
    assert!(!metadata.versioning_config_xml.is_empty());
    metadata.parse_all_configs(HostBed::new().ports()).await.unwrap();
    assert_eq!(
        metadata.encryption_config_xml, sse,
        "already-current XML is preserved verbatim"
    );
}

#[tokio::test]
async fn a_configured_key_service_does_not_reencrypt_target_metadata_that_already_has_a_key() {
    use s3lite_crypto::internal::kms;
    use s3lite_host_ports::HostBed;
    let bed = HostBed::new();
    bed.kms
        .svc_set(Some(Arc::from(kms::new_builtin("targets", &std::process::id().to_le_bytes().repeat(8)).unwrap())));
    let mut metadata = s3lite_bucket_types::new_bucket_metadata("archive");
    assert!(!metadata.targets_need_encryption(bed.ports()));
    metadata.bucket_targets_config_json = b"previously sealed targets".to_vec();
    metadata.bucket_targets_config_meta_json = b"previously sealed key".to_vec();
    let store = Store::new(Read::Missing);
    metadata
        .migrate_target_config(bed.ports(), &Ctx::background(), &store)
        .await
        .unwrap();
    assert_eq!(metadata.bucket_targets_config_meta_json, b"previously sealed key");
    assert!(store.puts.lock().unwrap().is_empty());
}
