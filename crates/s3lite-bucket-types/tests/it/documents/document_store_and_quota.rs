use super::{BUCKET_QUOTA_CONFIG_FILE, BUCKET_VERSIONING_CONFIG, Ctx, Read, Store, Timestamp, apply_bucket_config, bucket_config_payload, delete_config, new_bucket_metadata, read_config, replicated_bucket_config, save_config};

#[tokio::test]
async fn a_document_is_read_saved_and_deleted_and_each_failure_is_told_apart() {
    let ctx = Ctx::background();
    assert_eq!(read_config(&ctx, &Store::new(Read::Body(b"document".to_vec())), "f").await.unwrap(), b"document");
    let missing = read_config(&ctx, &Store::new(Read::Missing), "f").await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &s3lite_etcd::cmd::ConfigError::NotFound), "an absent object is an absent configuration");
    let empty = read_config(&ctx, &Store::new(Read::Body(Vec::new())), "f").await.unwrap_err();
    assert!(s3lite_errkit::has(&empty, &s3lite_etcd::cmd::ConfigError::NotFound), "and so is an empty one");
    assert!(read_config(&ctx, &Store::new(Read::Fails), "f").await.unwrap_err().to_string().contains("do not answer"));
    assert!(read_config(&ctx, &Store::new(Read::BrokenBody), "f").await.unwrap_err().to_string().contains("breaks"));

    save_config(&ctx, &Store::new(Read::Missing), "f", b"document").await.unwrap();
    let refused = Store { write_fails: true, ..Store::new(Read::Missing) };
    assert!(save_config(&ctx, &refused, "f", b"document").await.unwrap_err().to_string().contains("write fails"));
    delete_config(&ctx, &Store::new(Read::Missing), "f").await.unwrap();
    let refused = Store { delete_fails: true, ..Store::new(Read::Missing) };
    assert!(delete_config(&ctx, &refused, "f").await.unwrap_err().to_string().contains("delete fails"));
}

#[test]
fn a_bad_quota_document_is_refused_and_an_update_only_document_that_is_empty_changes_nothing() {
    assert!(bucket_config_payload("b", BUCKET_QUOTA_CONFIG_FILE, b"not json".to_vec(), false).is_err());
    let mut metadata = new_bucket_metadata("b");
    metadata.created = Timestamp::from_secs_nanos(1000, 0);
    let at = Timestamp::from_secs_nanos(2000, 0);
    assert!(!apply_bucket_config(&mut metadata, BUCKET_VERSIONING_CONFIG, Vec::<u8>::new(), at).unwrap(), "an empty update of the versioning is no update");
    assert!(apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, b"not json".to_vec(), at).is_err(), "the incoming document does not parse");
    // the stored document does not parse either: the comparison with it fails
    let (stored, _) = replicated_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE);
    *stored.expect("the quota is a replicated configuration") = b"not json".to_vec();
    let valid = br#"{"quota":1,"quotatype":"hard"}"#.to_vec();
    assert!(apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, valid, at).is_err());
}


const QUOTA: &[u8] = br#"{"quota":10,"quotatype":"hard"}"#;
const REPLACEMENT: &[u8] = br#"{"quota":20,"quotatype":"hard"}"#;

#[test]
fn an_equal_time_quota_removal_wins_over_the_document_and_older_writes_are_ignored() {
    let created = Timestamp::from_secs_nanos(1000, 0);
    let stale = Timestamp::from_secs_nanos(1900, 0);
    let updated = Timestamp::from_secs_nanos(2000, 0);
    let equivalent = br#"{ "quotatype": "hard", "quota": 10 }"#;
    let mut metadata = new_bucket_metadata("quota-bucket");
    metadata.created = created;

    assert!(!apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, [], created).unwrap());
    assert!(apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, QUOTA, updated).unwrap());
    assert!(!apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, equivalent, updated).unwrap());
    assert!(!apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, REPLACEMENT, stale).unwrap());
    assert_eq!((metadata.quota_config_json.as_slice(), metadata.quota_config_updated_at), (QUOTA, updated));
    assert!(apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, [], updated).unwrap());
    assert!(metadata.quota_config_json.is_empty());
}

/// A bucket whose quota was removed at `updated`, as it is read back from what was saved.
async fn resumed_after_removal(created: Timestamp, updated: Timestamp) -> s3lite_bucket_types::BucketMetadata {
    let bed = s3lite_host_ports::HostBed::new();
    let store = Store::new(Read::Missing);
    let mut metadata = new_bucket_metadata("quota-bucket");
    metadata.created = created;
    apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, QUOTA, updated).unwrap();
    apply_bucket_config(&mut metadata, BUCKET_QUOTA_CONFIG_FILE, [], updated).unwrap();

    metadata.save(bed.ports(), &Ctx::background(), &store).await.unwrap();
    let persisted = store.puts.lock().unwrap();
    assert_eq!(persisted.len(), 1);
    let mut resumed = s3lite_bucket_types::BucketMetadata::default();
    assert!(resumed.unmarshal_msg(&persisted[0].body[4..]).unwrap().is_empty());
    resumed
}

#[tokio::test]
async fn a_persisted_quota_removal_cannot_be_resurrected_by_older_or_equal_writes() {
    let created = Timestamp::from_secs_nanos(1000, 0);
    let updated = Timestamp::from_secs_nanos(2000, 0);
    let later = Timestamp::from_secs_nanos(2000, 1);
    let mut resumed = resumed_after_removal(created, updated).await;
    assert_eq!((resumed.created, resumed.quota_config_updated_at), (created, updated));
    assert!(resumed.quota_config_json.is_empty());

    for at in [Timestamp::default(), Timestamp::from_secs_nanos(900, 0), Timestamp::from_secs_nanos(1900, 0), updated] {
        assert!(!apply_bucket_config(&mut resumed, BUCKET_QUOTA_CONFIG_FILE, REPLACEMENT, at).unwrap());
        assert!(resumed.quota_config_json.is_empty());
    }
    let local = s3lite_bucket_types::local_bucket_config_updated_at(&resumed, BUCKET_QUOTA_CONFIG_FILE, updated);
    assert_eq!(local, later);
    assert!(apply_bucket_config(&mut resumed, BUCKET_QUOTA_CONFIG_FILE, REPLACEMENT, later).unwrap());
    assert_eq!((resumed.quota_config_json.as_slice(), resumed.quota_config_updated_at), (REPLACEMENT, later));
}

#[test]
fn rebasing_bucket_creation_preserves_a_real_source_timestamp() {
    let before = Timestamp::from_secs_nanos(1000, 0);
    let created = Timestamp::from_secs_nanos(2000, 0);
    let event = Timestamp::from_secs_nanos(3000, 0);
    let mut metadata = new_bucket_metadata("bucket");
    metadata.created = created;
    metadata.policy_config_updated_at = before;
    metadata.quota_config_updated_at = event;
    s3lite_bucket_types::rebase_bucket_config_defaults(&mut metadata, before);
    assert_eq!(metadata.policy_config_updated_at, created);
    assert_eq!(metadata.tagging_config_updated_at, created);
    assert_eq!(metadata.quota_config_updated_at, event);
    assert_eq!(
        s3lite_bucket_types::local_bucket_config_updated_at(&metadata, s3lite_bucket_types::BUCKET_POLICY_CONFIG, before),
        Timestamp::from_secs_nanos(2000, 1)
    );
}


#[test]
fn configuration_revisions_are_strictly_newer_than_creation_and_the_selected_document() {
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, local_bucket_config_updated_at, rebase_bucket_config_defaults};

    let created = Timestamp::from_secs_nanos(10, 0);
    let saved = Timestamp::from_secs_nanos(20, 0);
    let later = Timestamp::from_secs_nanos(30, 0);
    let mut metadata = new_bucket_metadata("reports");
    metadata.created = created;
    metadata.policy_config_updated_at = saved;
    rebase_bucket_config_defaults(&mut metadata, created);
    assert!(metadata.quota_config_updated_at.is_zero());
    assert_eq!(metadata.policy_config_updated_at, saved);
    let next = |file, at| local_bucket_config_updated_at(&metadata, file, at);
    assert_eq!(next(BUCKET_POLICY_CONFIG, saved), Timestamp::from_secs_nanos(20, 1));
    assert_eq!(next(BUCKET_POLICY_CONFIG, later), later);
    assert_eq!(next(BUCKET_QUOTA_CONFIG_FILE, created), Timestamp::from_secs_nanos(10, 1));
}

#[test]
fn a_configuration_change_applies_its_document_at_the_source_time() {
    use s3lite_bucket_types::BucketConfigChange;

    let later = Timestamp::from_secs_nanos(30, 0);
    let mut metadata = new_bucket_metadata("reports");
    metadata.created = Timestamp::from_secs_nanos(10, 0);
    let document = br#"{"size":7,"quotatype":"hard"}"#;
    let change = BucketConfigChange::new("reports", BUCKET_QUOTA_CONFIG_FILE, document.to_vec());
    assert!(change.parse && change.source_time.is_none());
    let change = change.unparsed().at_source_time(later);
    assert_eq!((change.bucket, change.file, change.source_time), ("reports", BUCKET_QUOTA_CONFIG_FILE, Some(later)));
    assert!(!change.parse && !change.lifecycle_delete);
    assert!(apply_bucket_config(&mut metadata, change.file, &change.data, later).unwrap());
    assert_eq!(metadata.quota_config_json, document);
    assert_eq!(metadata.quota_config_updated_at, later);
    assert!(metadata.policy_config_updated_at.is_zero());
}


#[test]
fn replicated_config_paths_access_their_own_document_and_revision() {
    use s3lite_bucket_types::{
        BUCKET_LIFECYCLE_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG, OBJECT_LOCK_CONFIG,
        is_replicated_bucket_config,
    };

    let mut metadata = new_bucket_metadata("reports");
    let version = Timestamp::from_secs_nanos(20, 0);
    let files = [OBJECT_LOCK_CONFIG, BUCKET_VERSIONING_CONFIG, BUCKET_POLICY_CONFIG, BUCKET_TAGGING_CONFIG];
    for (index, file) in files.into_iter().chain([BUCKET_SSE_CONFIG, BUCKET_QUOTA_CONFIG_FILE]).enumerate() {
        assert!(is_replicated_bucket_config(file));
        let (document, updated_at) = replicated_bucket_config(&mut metadata, file);
        document.unwrap().push(index as u8);
        *updated_at.unwrap() = version + std::time::Duration::from_secs(index as u64);
    }
    assert!(!is_replicated_bucket_config(BUCKET_LIFECYCLE_CONFIG));
    assert_eq!(replicated_bucket_config(&mut metadata, BUCKET_LIFECYCLE_CONFIG), (None, None));

    let documents = [
        (&metadata.object_lock_config_xml, metadata.object_lock_config_updated_at),
        (&metadata.versioning_config_xml, metadata.versioning_config_updated_at),
        (&metadata.policy_config_json, metadata.policy_config_updated_at),
        (&metadata.tagging_config_xml, metadata.tagging_config_updated_at),
        (&metadata.encryption_config_xml, metadata.encryption_config_updated_at),
        (&metadata.quota_config_json, metadata.quota_config_updated_at),
    ];
    let stored: Vec<_> = documents.into_iter().map(|(document, at)| (document.clone(), at.unix())).collect();
    let expected: Vec<_> = (0..6u8).map(|index| (vec![index], 20 + i64::from(index))).collect();
    assert_eq!(stored, expected);
}

#[test]
fn bucket_metadata_uses_the_latest_document_update_and_accepts_a_known_creation_override() {
    let mut metadata = new_bucket_metadata("reports");
    assert!(metadata.last_update().is_zero());
    metadata.created = Timestamp::from_secs_nanos(40, 0);
    metadata.policy_config_updated_at = Timestamp::from_secs_nanos(10, 0);
    metadata.cors_config_updated_at = Timestamp::from_secs_nanos(30, 0);
    metadata.bucket_targets_config_updated_at = Timestamp::from_secs_nanos(20, 0);
    assert_eq!(metadata.last_update(), metadata.cors_config_updated_at);
    metadata.bucket_targets_config_meta_updated_at = Timestamp::from_secs_nanos(35, 0);
    assert_eq!(metadata.last_update(), metadata.bucket_targets_config_meta_updated_at);

    metadata.set_created_at(Timestamp::default());
    assert_eq!(metadata.created.unix(), 40);
    metadata.set_created_at(Timestamp::from_secs_nanos(50, 0));
    assert_eq!(metadata.created.unix(), 50);
    assert_eq!(metadata.last_update().unix(), 35);
}

#[test]
fn the_quota_limit_prefers_a_hard_size_then_the_legacy_quota() {
    use s3lite_admin_types::{BucketQuota, HARD_QUOTA};

    assert_eq!(s3lite_bucket_types::get_bucket_quota_size(None), 0);
    let mut quota = BucketQuota { size: 50, quota: 70, ..Default::default() };
    assert_eq!(s3lite_bucket_types::get_bucket_quota_size(Some(&quota)), 0);
    quota.type_ = HARD_QUOTA.clone();
    assert_eq!(s3lite_bucket_types::get_bucket_quota_size(Some(&quota)), 50);
    quota.size = 0;
    assert_eq!(s3lite_bucket_types::get_bucket_quota_size(Some(&quota)), 70);
}

#[test]
fn a_metadata_lock_context_addresses_only_its_bucket() {
    use s3lite_bucket_types::{BucketMetadataLockedBucket, bucket_metadata_lock_held};

    let context = Ctx::background();
    assert!(!bucket_metadata_lock_held(&context, "reports"));
    let context = context.with_value(BucketMetadataLockedBucket("reports".to_string()));
    assert!(bucket_metadata_lock_held(&context.child(), "reports"));
    assert!(!bucket_metadata_lock_held(&context, "archive"));
}

#[test]
fn versioning_payloads_keep_enabled_versions_and_replace_exclusions_for_locked_buckets() {
    use s3lite_bucket_types::{ENABLED_BUCKET_OBJECT_LOCK_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG, OBJECT_LOCK_CONFIG};

    let suspended = b"<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>";
    let excluded = b"<VersioningConfiguration><Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes></VersioningConfiguration>";
    for document in [suspended.as_slice(), excluded.as_slice()] {
        let unchanged = bucket_config_payload("reports", BUCKET_VERSIONING_CONFIG, document.to_vec(), false).unwrap();
        assert_eq!(unchanged, (document.to_vec(), document.to_vec()));
        let forced = bucket_config_payload("reports", BUCKET_VERSIONING_CONFIG, document.to_vec(), true).unwrap();
        assert_eq!(forced, (ENABLED_BUCKET_VERSIONING_CONFIG.clone(), ENABLED_BUCKET_VERSIONING_CONFIG.clone()));
    }
    let enabled = b"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>".to_vec();
    assert_eq!(bucket_config_payload("reports", BUCKET_VERSIONING_CONFIG, enabled.clone(), true).unwrap(), (enabled.clone(), enabled));
    assert!(bucket_config_payload("reports", BUCKET_VERSIONING_CONFIG, b"broken".to_vec(), false).is_err());
    let lock = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.clone();
    assert_eq!(bucket_config_payload("reports", OBJECT_LOCK_CONFIG, lock.clone(), false).unwrap(), (lock.clone(), lock));
    assert!(bucket_config_payload("reports", OBJECT_LOCK_CONFIG, b"broken".to_vec(), false).is_err());
}

#[tokio::test]
async fn parsed_bucket_documents_preserve_sse_and_cors_and_enable_versions_for_object_lock() {
    use s3lite_bucket_types::{BUCKET_SSE_CONFIG, ENABLED_BUCKET_OBJECT_LOCK_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG};

    let bed = s3lite_host_ports::HostBed::new();
    let mut metadata = new_bucket_metadata("reports");
    assert!(!metadata.versioning());
    assert!(!metadata.object_locking());
    metadata.lock_enabled = true;
    assert!(metadata.versioning() && metadata.object_locking());
    metadata.lock_enabled = false;
    metadata.encryption_config_xml = b"<BucketSSEConfig><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></BucketSSEConfig>".to_vec();
    metadata.cors_config_xml = b"<CORSConfiguration><CORSRule><AllowedOrigin>https://example.invalid</AllowedOrigin><AllowedMethod>GET</AllowedMethod></CORSRule></CORSConfiguration>".to_vec();
    metadata.quota_config_json = br#"{"size":100,"quotatype":"hard"}"#.to_vec();
    metadata.notification_config_xml = b"<NotificationConfiguration xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"/>".to_vec();
    metadata.versioning_config_xml = b"<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>".to_vec();
    metadata.object_lock_config_xml = ENABLED_BUCKET_OBJECT_LOCK_CONFIG.clone();
    metadata.parse_all_configs(bed.ports()).await.unwrap();

    assert!(metadata.versioning() && metadata.object_locking());
    assert_eq!(metadata.versioning_config_xml, *ENABLED_BUCKET_VERSIONING_CONFIG);
    assert!(metadata.encryption_config_xml.starts_with(b"<ServerSideEncryptionConfiguration"));
    assert_eq!(metadata.sse_config.as_ref().unwrap().rules.len(), 1);
    assert_eq!(metadata.cors_config.as_ref().unwrap().cors_rules.len(), 1);
    assert!(metadata.cors_config_err.is_none());
    assert_eq!(metadata.quota_config.as_ref().unwrap().size, 100);
    let sse = metadata.encryption_config_xml;
    assert_eq!(bucket_config_payload("reports", BUCKET_SSE_CONFIG, sse.clone(), false).unwrap(), (sse.clone(), sse));
    assert!(bucket_config_payload("reports", BUCKET_SSE_CONFIG, b"broken".to_vec(), false).is_err());

    let mut enabled = new_bucket_metadata("reports");
    enabled.versioning_config_xml = ENABLED_BUCKET_VERSIONING_CONFIG.clone();
    enabled.parse_all_configs(bed.ports()).await.unwrap();
    assert!(enabled.versioning());
    assert!(!enabled.object_locking());
}
