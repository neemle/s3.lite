use super::{Arc, Ctx, HashMap, Read, Store, Timestamp, apply_bucket_config, bucket_config_payload};


fn config_file(file: &'static str) -> s3lite_bucket_types::BucketConfigFile<'static> {
    s3lite_bucket_types::BucketConfigFile { bucket: "photos", file, lock_enabled: false }
}

/// A bucket document whose creation time was set, with that time.
fn created_bucket() -> (s3lite_bucket_types::BucketMetadata, Timestamp) {
    let mut metadata = s3lite_bucket_types::new_bucket_metadata("photos");
    metadata.created = Timestamp::default();
    metadata.set_created_at(Timestamp::default());
    assert!(!metadata.created.is_zero());
    let created = metadata.created;
    (metadata, created)
}

#[test]
fn an_empty_policy_is_no_document_and_a_fifo_quota_or_broken_policy_is_refused() {
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE};

    let blank = br#"{"Version":"2012-10-17","Statement":[]}"#;
    let (document, key) = bucket_config_payload("photos", BUCKET_POLICY_CONFIG, blank.to_vec(), false).unwrap();
    assert!(document.is_empty() && key.is_empty());
    let fifo = br#"{"quotatype":"fifo","quota":42}"#.to_vec();
    let refused = bucket_config_payload("photos", BUCKET_QUOTA_CONFIG_FILE, fifo, false).unwrap_err();
    assert!(refused.to_string().contains("fifo"));
    assert!(bucket_config_payload("photos", BUCKET_POLICY_CONFIG, b"{invalid".to_vec(), false).is_err());
}

#[test]
fn a_blank_or_unreadable_old_input_is_no_candidate_against_the_creation_baseline() {
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, new_bucket_config_state};

    let (_, created) = created_bucket();
    let old_stamp = created - std::time::Duration::from_secs(1);
    let policy = config_file(BUCKET_POLICY_CONFIG);
    let quota = config_file(BUCKET_QUOTA_CONFIG_FILE);
    let baseline = new_bucket_config_state(policy, Vec::new(), Timestamp::default(), created).unwrap();
    assert_eq!(baseline.at, created);
    assert!(!baseline.candidate());
    let invalid = new_bucket_config_state(quota, Vec::new(), old_stamp, created).unwrap();
    assert!(!invalid.candidate());
    assert!(baseline.ordering(&invalid).is_gt());
}

#[test]
fn an_input_without_a_creation_time_or_without_a_document_is_not_replicated() {
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE, BUCKET_VERSIONING_CONFIG, new_bucket_config_state};

    let (_, created) = created_bucket();
    let old_stamp = created - std::time::Duration::from_secs(1);
    let quota = config_file(BUCKET_QUOTA_CONFIG_FILE);
    let legacy = new_bucket_config_state(quota, Vec::new(), old_stamp, Timestamp::zero()).unwrap();
    assert!(!legacy.valid && !legacy.candidate());
    let later = created + std::time::Duration::from_secs(1);
    let absent = new_bucket_config_state(config_file(BUCKET_VERSIONING_CONFIG), Vec::new(), later, created).unwrap();
    assert!(absent.valid && !absent.real && !absent.candidate());
    let baseline = new_bucket_config_state(config_file(BUCKET_POLICY_CONFIG), Vec::new(), Timestamp::default(), created);
    assert!(absent.ordering(&baseline.unwrap()).is_eq());
}

#[test]
fn bucket_defaults_and_old_replication_inputs_preserve_the_known_state() {
    use s3lite_bucket_types::{BUCKET_TAGGING_CONFIG, BUCKET_VERSIONING_CONFIG};

    let (mut metadata, created) = created_bucket();
    let later = created + std::time::Duration::from_secs(1);
    assert!(!apply_bucket_config(&mut metadata, BUCKET_VERSIONING_CONFIG, Vec::new(), created).unwrap());
    let versioning = br#"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"#;
    assert!(apply_bucket_config(&mut metadata, BUCKET_VERSIONING_CONFIG, versioning, later).unwrap());
    assert_eq!(metadata.versioning_config_xml, versioning);
    let tagging = br#"<Tagging><TagSet><Tag><Key>color</Key><Value>blue</Value></Tag></TagSet></Tagging>"#.to_vec();
    metadata.created = created - std::time::Duration::from_secs(1);
    metadata.tagging_config_updated_at = created + std::time::Duration::from_secs(2);
    assert!(!apply_bucket_config(&mut metadata, BUCKET_TAGGING_CONFIG, tagging, created).unwrap());
}

#[test]
fn a_lifecycle_document_is_stored_and_replicated_as_written() {
    use s3lite_bucket_types::BUCKET_LIFECYCLE_CONFIG;

    let lifecycle = br#"<LifecycleConfiguration><Rule><ID>retire</ID><Status>Enabled</Status><Expiration><Days>30</Days></Expiration></Rule></LifecycleConfiguration>"#.to_vec();
    let payload = bucket_config_payload("photos", BUCKET_LIFECYCLE_CONFIG, lifecycle.clone(), false).unwrap();
    assert_eq!(payload, (lifecycle.clone(), lifecycle));
}


/// One bucket document for every configuration that can be stored broken.
fn corrupted_documents() -> Vec<(&'static str, s3lite_bucket_types::BucketMetadata)> {
    use s3lite_bucket_types::BucketMetadata as Document;

    let broken = || b"<broken".to_vec();
    let empty = Document::default;
    vec![
        ("policy", Document { policy_config_json: b"{broken".to_vec(), ..empty() }),
        ("notification", Document { notification_config_xml: broken(), ..empty() }),
        ("lifecycle", Document { lifecycle_config_xml: broken(), ..empty() }),
        ("encryption", Document { encryption_config_xml: broken(), ..empty() }),
        ("tags", Document { tagging_config_xml: broken(), ..empty() }),
        ("object lock", Document { object_lock_config_xml: broken(), ..empty() }),
        ("versioning", Document { versioning_config_xml: broken(), ..empty() }),
        ("replication", Document { replication_config_xml: broken(), ..empty() }),
    ]
}

#[tokio::test]
async fn corrupted_documents_stop_before_persistence_and_keep_trailing_configs_unparsed() {
    use s3lite_host_ports::HostBed;

    let bed = HostBed::new();
    let ctx = Ctx::background();
    let store = Store::new(Read::Missing);
    for (file, mut metadata) in corrupted_documents() {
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
