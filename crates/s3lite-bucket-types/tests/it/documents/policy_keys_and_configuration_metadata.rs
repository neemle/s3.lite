use super::{Ctx, FailingLock, ObjectInfo, Read, Store, SysDirs, Timestamp, adopt_bucket_created, bucket_config_payload, check_config, check_object_locked_for_overwrite, new_bucket_metadata};

#[test]
fn a_policy_comparison_key_keeps_the_id_and_ignores_field_and_action_order() {
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, canonical_bucket_policy, parse_bucket_policy_strict_bytes};

    let first = br#"{"ID":"reports","Version":"2012-10-17","Statement":[{"Sid":"Read","Effect":"Allow","Principal":{"AWS":"*"},"Action":["s3:GetObject","s3:PutObject"],"Resource":["arn:aws:s3:::reports/*"]}]}"#;
    let reordered = br#"{"Statement":[{"Resource":["arn:aws:s3:::reports/*"],"Action":["s3:PutObject","s3:GetObject"],"Principal":{"AWS":"*"},"Effect":"Allow","Sid":"Read"}],"Version":"2012-10-17","ID":"reports"}"#;
    let (_, key) = bucket_config_payload("reports", BUCKET_POLICY_CONFIG, first.to_vec(), false).unwrap();
    let (stored, same_key) = bucket_config_payload("reports", BUCKET_POLICY_CONFIG, reordered.to_vec(), false).unwrap();
    assert_eq!(stored, reordered);
    assert_eq!(same_key, key);
    let parsed = parse_bucket_policy_strict_bytes(first, "reports").unwrap();
    assert_eq!(canonical_bucket_policy(&parsed).unwrap(), Some(key.clone()));
    let key: serde_json::Value = serde_json::from_slice(&key).unwrap();
    assert_eq!(key["ID"], "reports");
    assert_eq!(key["Statement"][0]["Sid"], "Read");
    assert_eq!(canonical_bucket_policy(&Default::default()).unwrap(), None);
}

#[tokio::test]
async fn an_overwrite_is_not_judged_when_the_lock_configuration_cannot_be_read() {
    let dirs = SysDirs::standard();
    let stored: s3lite_ports::cmd::GetObjectInfoFn = std::sync::Arc::new(|_, _, _, _| Box::pin(async { Ok(ObjectInfo::default()) }));
    let error = check_object_locked_for_overwrite(&FailingLock, &Ctx::background(), (&dirs, "b", "o"), &stored).await.unwrap_err();
    assert!(error.to_string().contains("cannot be read"));
}

mod metadata_encryption {
    use s3lite_bucket_types::{decrypt_bucket_metadata, encrypt_bucket_metadata};
    use s3lite_crypto::internal::kms;
    use s3lite_host_ports::HostBed;
    use std::collections::HashMap;
    use std::sync::Arc;

    fn bed_with_kms() -> HostBed {
        let bed = HostBed::new();
        bed.kms.svc_set(Some(Arc::new(*kms::new_builtin("my-key", &std::process::id().to_le_bytes().repeat(8)).expect("a builtin key"))));
        bed
    }

    #[tokio::test]
    async fn a_document_is_sealed_with_the_kms_and_read_back_only_whole() {
        let bed = bed_with_kms();
        let context = || kms::Context(HashMap::from([("bucket".to_string(), "b".to_string())]));
        let (sealed, metadata) = encrypt_bucket_metadata(bed.ports(), bed.ports(), "b", b"the document", context()).await.unwrap();
        assert_ne!(sealed, b"the document");
        let metadata: HashMap<String, String> = serde_json::from_slice(&metadata).unwrap();
        assert_eq!(decrypt_bucket_metadata(bed.ports(), &sealed, "b", &metadata, context()).await.unwrap(), b"the document");
        let mut damaged = sealed.clone();
        let last = damaged.len() - 1;
        damaged[last] ^= 1;
        assert!(decrypt_bucket_metadata(bed.ports(), &damaged, "b", &metadata, context()).await.is_err(), "a damaged package is refused");
        assert!(decrypt_bucket_metadata(bed.ports(), &sealed, "b", &HashMap::new(), context()).await.is_err(), "so is a document without its key");
        assert!(decrypt_bucket_metadata(bed.ports(), &sealed, "other", &metadata, context()).await.is_err(), "and the key of another bucket is no key");
    }

    #[tokio::test]
    async fn without_a_kms_a_document_stays_as_it_is_and_a_sealed_one_cannot_be_read() {
        let bed = HostBed::new();
        let (plain, metadata) = encrypt_bucket_metadata(bed.ports(), bed.ports(), "b", b"the document", kms::Context::default()).await.unwrap();
        assert_eq!((plain.as_slice(), metadata.is_empty()), (b"the document".as_slice(), true));
        assert!(decrypt_bucket_metadata(bed.ports(), b"sealed", "b", &HashMap::new(), kms::Context::default()).await.is_err());
    }
}

#[tokio::test]
async fn a_configuration_is_checked_for_what_the_store_says_of_it() {
    let ctx = Ctx::background();
    check_config(&ctx, &Store::new(Read::Body(b"x".to_vec())), "f").await.unwrap();
    let missing = check_config(&ctx, &Store::new(Read::Missing), "f").await.unwrap_err();
    assert!(s3lite_errkit::has(&missing, &s3lite_etcd::cmd::ConfigError::NotFound), "an absent object is an absent configuration");
    let failing = check_config(&ctx, &Store::new(Read::Fails), "f").await.unwrap_err();
    assert!(failing.to_string().contains("do not answer") && !s3lite_errkit::has(&failing, &s3lite_etcd::cmd::ConfigError::NotFound));
}

#[test]
fn the_creation_time_of_a_bucket_is_adopted_when_the_object_layer_knows_it() {
    let mut metadata = new_bucket_metadata("b");
    let known = s3lite_types::cmd::BucketInfo { created: Timestamp::from_secs_nanos(1000, 0), ..Default::default() };
    adopt_bucket_created(&mut metadata, Ok(known)).unwrap();
    assert_eq!(metadata.created, Timestamp::from_secs_nanos(1000, 0));
    let mut other = new_bucket_metadata("b");
    let unknown = adopt_bucket_created(&mut other, Ok(s3lite_types::cmd::BucketInfo::default())).unwrap_err();
    assert!(unknown.to_string().contains("creation time is unknown") && other.created.is_zero());
    assert!(adopt_bucket_created(&mut other, Err(anyhow::anyhow!("the layer fails"))).unwrap_err().to_string().contains("layer fails"));
}

#[test]
fn policy_and_quota_payload_keys_are_stable_and_empty_policy_is_a_deletion() {
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, BUCKET_QUOTA_CONFIG_FILE};

    let policy = br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":"*"},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::b/*"]}
    ]}"#;
    let (stored, key) = bucket_config_payload("b", BUCKET_POLICY_CONFIG, policy.to_vec(), false).unwrap();
    assert_eq!(stored, policy);
    assert!(!key.is_empty());
    assert_eq!(
        bucket_config_payload("b", BUCKET_POLICY_CONFIG, b"null".to_vec(), false).unwrap(),
        (Vec::new(), Vec::new())
    );
    assert_eq!(bucket_config_payload("b", BUCKET_POLICY_CONFIG, Vec::new(), false).unwrap(), (Vec::new(), Vec::new()));

    let quota = br#"{"quota":0,"quotatype":"hard"}"#.to_vec();
    let (stored, key) = bucket_config_payload("b", BUCKET_QUOTA_CONFIG_FILE, quota.clone(), false).unwrap();
    assert_eq!(stored, quota);
    assert!(!key.is_empty(), "a parsed zero quota remains a stored configuration");
    assert!(bucket_config_payload("b", BUCKET_QUOTA_CONFIG_FILE, b"not json".to_vec(), false).is_err());
}

#[test]
fn bucket_metadata_messagepack_keeps_a_prefix_returns_trailing_bytes_and_decodes_fields() {
    let source = s3lite_bucket_types::BucketMetadata {
        name: "b".into(),
        lock_enabled: true,
        policy_config_json: br#"{"Version":"2012-10-17"}"#.to_vec(),
        quota_config_json: br#"{"quota":10}"#.to_vec(),
        ..Default::default()
    };
    let encoded = source.marshal_msg(b"pre".to_vec()).unwrap();
    assert_eq!(&encoded[..3], b"pre");
    let mut with_tail = encoded[3..].to_vec();
    with_tail.extend_from_slice(b"tail");
    let mut decoded = s3lite_bucket_types::BucketMetadata::default();
    let remainder = decoded.unmarshal_msg(&with_tail).unwrap();
    assert_eq!(remainder, b"tail");
    assert_eq!(decoded.name, "b");
    assert!(decoded.lock_enabled);
    assert_eq!(decoded.policy_config_json, source.policy_config_json);
    assert_eq!(decoded.quota_config_json, source.quota_config_json);
}

#[test]
fn a_valid_tagging_document_is_stored_and_an_empty_one_deletes_it() {
    let xml = b"<Tagging><TagSet><Tag><Key>k</Key><Value>v</Value></Tag></TagSet></Tagging>".to_vec();
    let payload = bucket_config_payload("b", s3lite_bucket_types::BUCKET_TAGGING_CONFIG, xml.clone(), false).unwrap();
    assert_eq!(payload, (xml.clone(), xml));
    assert_eq!(
        bucket_config_payload("b", s3lite_bucket_types::BUCKET_TAGGING_CONFIG, Vec::new(), false).unwrap(),
        (Vec::new(), Vec::new())
    );
    assert!(bucket_config_payload("b", s3lite_bucket_types::BUCKET_TAGGING_CONFIG, b"<Tagging>".to_vec(), false).is_err());
}

#[tokio::test]
async fn saving_bucket_metadata_writes_the_header_path_and_messagepack_record() {
    use s3lite_bucket_types::{BUCKET_METADATA_FILE, BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION};
    use s3lite_host_ports::HostBed;
    use s3lite_kernel::domain::kernel::pathx;
    use s3lite_types::reloc::misc::BUCKET_META_PREFIX;

    let bed = HostBed::new();
    let store = Store::new(Read::Missing);
    let mut metadata = new_bucket_metadata("saved-bucket");
    metadata.created = Timestamp::from_secs_nanos(1000, 0);
    assert!(metadata.save(bed.ports(), &Ctx::background(), &store).await.is_ok());

    let puts = store.puts.lock().unwrap();
    assert_eq!(puts.len(), 1);
    let put = &puts[0];
    assert_eq!(put.bucket, store.dirs.meta());
    assert_eq!(put.object, pathx::join(&[BUCKET_META_PREFIX, "saved-bucket", BUCKET_METADATA_FILE]));
    assert!(put.max_parity);
    assert_eq!(u16::from_le_bytes([put.body[0], put.body[1]]), BUCKET_METADATA_FORMAT);
    assert_eq!(u16::from_le_bytes([put.body[2], put.body[3]]), BUCKET_METADATA_VERSION);
    let mut decoded = s3lite_bucket_types::BucketMetadata::default();
    assert!(decoded.unmarshal_msg(&put.body[4..]).unwrap().is_empty());
    assert_eq!(decoded.name, "saved-bucket");
    assert_eq!(decoded.created, metadata.created);
}

#[tokio::test]
async fn invalid_cors_and_target_documents_fail_before_the_metadata_put() {
    use s3lite_host_ports::HostBed;

    let bed = HostBed::new();
    let store = Store::new(Read::Missing);
    let mut cors = new_bucket_metadata("b");
    cors.cors_config_xml = b"not xml".to_vec();
    assert!(cors.save(bed.ports(), &Ctx::background(), &store).await.is_err());
    assert!(store.puts.lock().unwrap().is_empty());

    let mut targets = new_bucket_metadata("b");
    targets.bucket_targets_config_json = b"not json".to_vec();
    assert!(targets.save(bed.ports(), &Ctx::background(), &store).await.is_err());
    assert!(store.puts.lock().unwrap().is_empty());
}

#[tokio::test]
async fn plaintext_target_configs_parse_and_skip_migration_without_a_key_service() {
    let bed = s3lite_host_ports::HostBed::new();
    let host = bed.ports();
    let ctx = Ctx::background();
    let store = Store::new(Read::Missing);
    let targets = br#"{"targets":[{"sourcebucket":"source","targetbucket":"destination","endpoint":"example.invalid","type":"replication"}]}"#;
    let attributes = br#"{"unrelated":"keep"}"#;

    let absent = s3lite_bucket_types::parse_bucket_target_config(host, "source", b"", b"invalid metadata").await.unwrap();
    assert!(absent.is_none());
    assert!(s3lite_bucket_types::parse_bucket_target_config(host, "source", targets, b"invalid metadata").await.is_err());
    let mut metadata = new_bucket_metadata("source");
    metadata.bucket_targets_config_json = targets.to_vec();
    metadata.bucket_targets_config_meta_json = attributes.to_vec();
    metadata.parse_all_configs(host).await.unwrap();
    let parsed = metadata.bucket_target_config.as_ref().unwrap();
    assert_eq!(parsed.targets.len(), 1);
    let target = &parsed.targets[0];
    assert_eq!((target.source_bucket.as_str(), target.target_bucket.as_str(), target.endpoint.as_str()), ("source", "destination", "example.invalid"));

    metadata.bucket_targets_config_meta_json.clear();
    assert!(!metadata.targets_need_encryption(host));
    metadata.migrate_target_config(host, &ctx, &store).await.unwrap();
    assert_eq!(metadata.bucket_targets_config_json, targets);
    assert!(metadata.bucket_targets_config_meta_json.is_empty());
    assert!(store.events.lock().unwrap().is_empty());
    let (plain, envelope) = s3lite_bucket_types::encrypt_bucket_metadata(host, host, "source", targets, s3lite_bucket_types::bucket_targets_kms_context("source")).await.unwrap();
    assert_eq!(plain, targets);
    assert!(envelope.is_empty());
}

#[test]
fn legacy_configuration_application_preserves_timestamps_and_ignores_unrelated_keys() {
    use s3lite_bucket_types::{BUCKET_POLICY_CONFIG, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE};
    use std::collections::HashMap;

    let created = Timestamp::from_secs_nanos(1000, 0);
    let existing = Timestamp::from_secs_nanos(2000, 0);
    let mut metadata = new_bucket_metadata("b");
    metadata.created = created;
    metadata.policy_config_updated_at = existing;
    metadata.lock_enabled = true;
    metadata.apply_legacy_configs(&HashMap::from([
        (BUCKET_POLICY_CONFIG.to_string(), b"policy".to_vec()),
        (LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE.to_string(), LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG.as_bytes().to_vec()),
        ("unrelated".to_string(), b"ignored".to_vec()),
    ]));

    assert_eq!(metadata.policy_config_json, b"policy");
    assert!(!metadata.lock_enabled);
    assert!(!metadata.object_lock_config_xml.is_empty());
    assert!(!metadata.versioning_config_xml.is_empty());
    assert_eq!(metadata.policy_config_updated_at, existing);
    assert_eq!(metadata.quota_config_updated_at, created);
    assert!(metadata.bucket_targets_config_json.is_empty());
}
