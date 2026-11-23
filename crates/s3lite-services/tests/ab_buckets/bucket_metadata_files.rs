//! The metadata file of a bucket: how it is read and written, the migration of the configuration files of older releases,
//! the encryption of the remote targets, and the parsing of every configuration kind.
use anyhow::Error;
use crate::common::{
    BUCKET, Failure, POLICY_DOCUMENT, QUOTA_DOCUMENT, cors_document, ctx, encoded_metadata,
    lifecycle_document, lock_document, metadata_file, metadata_sys, put_system_file,
    remove_metadata_file, server_with_bucket, sse_document, tagging_document, versioning_document,
};
use s3lite_bucket_meta::load_bucket_metadata;
use s3lite_erasure::env::EngineHost;
use s3lite_etcd::cmd::ConfigError;
use s3lite_iam::AuthPorts;
use s3lite_metacache::host::MetacacheHost;
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_replication::{ActiveWorkerStatUpdate, ReplicationStateSlots};
use s3lite_scanner::data_usage_cache::DataUsageCacheIO;
use s3lite_service_core::cmd::{
    BUCKET_LIFECYCLE_CONFIG, BUCKET_NOTIFICATION_CONFIG, BUCKET_POLICY_CONFIG,
    BUCKET_QUOTA_CONFIG_FILE, BUCKET_REPLICATION_CONFIG, BUCKET_SSE_CONFIG, BUCKET_TAGGING_CONFIG,
    BUCKET_TARGETS_FILE, BucketConfigDocuments, BucketConfigUpdates, BucketEncryptionQueries,
    BucketMetadata, BucketMetadataRefresh, BucketMetadataRegistry, BucketMetadataStore,
    BucketObjectLockQueries, BucketPolicyQueries, BucketQuotaQueries, BucketReplicationSources,
    BucketVersioningQueries, ENABLED_BUCKET_OBJECT_LOCK_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG,
    EncryptionError, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG,
    LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE, OBJECT_LOCK_CONFIG, bucket_metadata_lock_held,
    bucket_targets_kms_context, cfg, decrypt_bucket_metadata, document, encrypt_bucket_metadata,
    new_bucket_metadata, read_bucket_metadata,
};
use s3lite_service_core::cmd::bucket_metadata_loading::{load_bucket_metadata_parse, lock_bucket_metadata};
use s3lite_service_core::cmd::hub_ports::{
    KmsAccess, LifecycleSysHandle, NotificationTargets, ReplicationStatsReports,
    ReplicationStatsUpdates, TierConfigEditing,
};
use s3lite_types::domain::types::typed_errors::RequestError;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::internal::kms;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

fn builtin_kms() -> Arc<kms::KMS> {
    Arc::new(*kms::new_builtin("default-key", &[7u8; 32]).expect("the built-in KMS"))
}

#[test]
fn the_metadata_of_a_new_bucket_has_empty_defaults_and_knows_whether_it_versions_or_locks() {
    let metadata = new_bucket_metadata("fresh");
    assert_eq!(metadata.name, "fresh");
    assert!(metadata.notification_config.is_some() && metadata.quota_config.is_some() && metadata.bucket_target_config.is_some());
    assert!(!metadata.versioning() && !metadata.object_locking());
    assert!(metadata.last_update().is_zero());
    assert!(metadata.msgsize() >= 512 + "fresh".len());

    let legacy_lock = BucketMetadata { lock_enabled: true, ..Default::default() };
    assert!(legacy_lock.versioning() && legacy_lock.object_locking());
    let versioned = BucketMetadata { versioning_config_xml: versioning_document("Enabled").into_bytes(), ..Default::default() };
    let mut parsed = versioned.clone();
    parsed.versioning_config = Some(Arc::new(s3lite_services::internal::bucket::versioning::parse_config(&mut versioning_document("Enabled").as_bytes()).unwrap()));
    assert!(parsed.versioning() && !parsed.object_locking());
    let mut locked = BucketMetadata::default();
    locked.object_lock_config = Some(Arc::new(s3lite_services::internal::bucket::object::lock::parse_object_lock_config(&mut lock_document().as_bytes()).unwrap()));
    assert!(locked.versioning() && locked.object_locking(), "object lock implies versioning");
}

#[test]
fn the_creation_time_is_kept_unless_a_site_replicates_another() {
    let mut metadata = BucketMetadata::default();
    metadata.set_created_at(Timestamp::zero());
    let stamped = metadata.created;
    assert!(!stamped.is_zero());
    metadata.set_created_at(Timestamp::zero());
    assert_eq!(metadata.created, stamped);
    let replicated = Timestamp::from_unix(1_600_000_000, 0).unwrap();
    metadata.set_created_at(replicated);
    assert_eq!(metadata.created, replicated);
    let mut fresh = BucketMetadata::default();
    fresh.set_created_at(replicated);
    assert_eq!(fresh.created, replicated);
}

#[test]
fn the_unset_update_times_follow_the_creation_of_the_bucket() {
    let created = Timestamp::from_unix(1_600_000_000, 0).unwrap();
    let kept = Timestamp::from_unix(1_700_000_000, 0).unwrap();
    let mut metadata = BucketMetadata { created, policy_config_updated_at: kept, ..Default::default() };
    metadata.default_timestamps();
    assert_eq!(metadata.policy_config_updated_at, kept);
    assert_eq!(metadata.tagging_config_updated_at, created);
    assert_eq!(metadata.bucket_targets_config_meta_updated_at, created);
    assert!(metadata.cors_config_updated_at.is_zero(), "the CORS time is not defaulted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_metadata_file_is_read_only_when_it_has_the_header_and_a_document() {
    let server = server_with_bucket("bmf-read").await;
    let ctx = ctx();
    let objects = server.objects();

    let (metadata, error) = read_bucket_metadata(&ctx, &objects, "").await;
    assert!(metadata.name.is_empty() && s3lite_errkit::has(&error.unwrap(), &RequestError::InvalidArgument));

    let (metadata, error) = read_bucket_metadata(&ctx, &objects, BUCKET).await;
    assert!(error.is_none() && metadata.name == BUCKET && !metadata.created.is_zero(), "the making of the bucket wrote its metadata");
    remove_metadata_file(&server, BUCKET).await;
    let (metadata, error) = read_bucket_metadata(&ctx, &objects, BUCKET).await;
    assert_eq!(metadata.name, BUCKET);
    assert!(has_not_found(&error.unwrap()), "no file is a missing configuration");

    let mut stored = new_bucket_metadata(BUCKET);
    stored.created = Timestamp::from_unix(1_600_000_000, 0).unwrap();
    stored.policy_config_json = POLICY_DOCUMENT.as_bytes().to_vec();
    let good = encoded_metadata(&stored);
    put_system_file(&server, &metadata_file(BUCKET), &good).await;
    let (metadata, error) = read_bucket_metadata(&ctx, &objects, BUCKET).await;
    assert!(error.is_none());
    assert_eq!(metadata.policy_config_json, POLICY_DOCUMENT.as_bytes());

    for (name, bytes, message) in [
        ("too short", b"abc".to_vec(), "no data"),
        ("format", [vec![9, 0, 1, 0], good[4..].to_vec()].concat(), "unknown format: 9"),
        ("version", [vec![1, 0, 9, 0], good[4..].to_vec()].concat(), "unknown version: 9"),
        ("document", [good[..4].to_vec(), vec![0xc1, 0xc1, 0xc1]].concat(), ""),
    ] {
        put_system_file(&server, &metadata_file(BUCKET), &bytes).await;
        let (_, error) = read_bucket_metadata(&ctx, &objects, BUCKET).await;
        let error = error.unwrap_or_else(|| panic!("{name} is refused"));
        assert!(error.to_string().contains(message), "{name}: {error:#}");
    }
}

fn has_not_found(error: &Error) -> bool {
    s3lite_errkit::has(error, &ConfigError::NotFound)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_without_a_metadata_file_loads_as_new_and_a_corrupt_file_does_not_load() {
    let server = server_with_bucket("bmf-load").await;
    let ctx = ctx();
    let objects = server.objects();

    let fresh = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    assert_eq!(fresh.name, BUCKET);
    assert!(fresh.policy_config.is_none());

    put_system_file(&server, &metadata_file(BUCKET), b"corrupt").await;
    assert!(load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.is_err());

    // a document that does not parse stops the load, unless parsing is not asked for
    let mut stored = new_bucket_metadata(BUCKET);
    stored.created = Timestamp::from_unix(1_600_000_000, 0).unwrap();
    stored.policy_config_json = b"{broken".to_vec();
    put_system_file(&server, &metadata_file(BUCKET), &encoded_metadata(&stored)).await;
    assert!(load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.is_err());
    let raw = load_bucket_metadata_parse(server.app, &ctx, &objects, BUCKET, false).await.unwrap();
    assert_eq!(raw.policy_config_json, b"{broken");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cors_document_that_does_not_parse_leaves_the_rest_of_the_metadata_usable() {
    let server = server_with_bucket("bmf-cors").await;
    let ctx = ctx();
    let objects = server.objects();
    let mut stored = new_bucket_metadata(BUCKET);
    stored.created = Timestamp::from_unix(1_600_000_000, 0).unwrap();
    stored.default_timestamps();
    stored.tagging_config_xml = tagging_document().into_bytes();
    stored.cors_config_xml = b"<CORSConfiguration>".to_vec();
    put_system_file(&server, &metadata_file(BUCKET), &encoded_metadata(&stored)).await;

    let loaded = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    assert!(loaded.cors_config.is_none() && loaded.cors_config_err.is_some());
    assert!(loaded.tagging_config.is_some());
    // it cannot be written back until it is repaired
    let mut again = loaded.clone();
    let error = again.save(server.app.host_ports(), &ctx, &objects).await.failure();
    assert!(error.to_string().contains("invalid bucket CORS configuration"), "{error:#}");

    let sys = metadata_sys(&server);
    sys.reset();
    sys.get_config(&ctx, BUCKET).await.2.unwrap();
    assert!(sys.get_resident_cors_config(BUCKET).failure().to_string().contains("invalid bucket CORS"));
    assert!(sys.get_cors_config_xml(BUCKET).await.failure().to_string().contains("invalid bucket CORS"));

    // a repaired document is served as it was stored
    let mut repaired = loaded;
    repaired.cors_config_xml = cors_document().into_bytes();
    repaired.save(server.app.host_ports(), &ctx, &objects).await.unwrap();
    assert!(repaired.cors_config.is_some() && repaired.cors_config_err.is_none());
    sys.reset();
    assert_eq!(sys.get_cors_config_xml(BUCKET).await.unwrap().0, cors_document().as_bytes());
    sys.get_resident_cors_config(BUCKET).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_configuration_kind_is_parsed() {
    let server = server_with_bucket("bmf-parse").await;
    let cfg = server.app.host_ports();
    let mut metadata = BucketMetadata {
        name: BUCKET.into(),
        policy_config_json: POLICY_DOCUMENT.as_bytes().to_vec(),
        notification_config_xml: format!(r#"<NotificationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"></NotificationConfiguration>"#).into_bytes(),
        lifecycle_config_xml: lifecycle_document().into_bytes(),
        encryption_config_xml: sse_document().into_bytes(),
        tagging_config_xml: tagging_document().into_bytes(),
        object_lock_config_xml: lock_document().into_bytes(),
        quota_config_json: QUOTA_DOCUMENT.as_bytes().to_vec(),
        cors_config_xml: cors_document().into_bytes(),
        ..Default::default()
    };
    metadata.parse_all_configs(cfg).await.unwrap();
    assert!(metadata.policy_config.is_some() && metadata.notification_config.is_some() && metadata.lifecycle_config.is_some());
    assert!(metadata.sse_config.is_some() && metadata.tagging_config.is_some() && metadata.object_lock_config.is_some());
    assert!(metadata.quota_config.is_some() && metadata.cors_config.is_some() && metadata.bucket_target_config.is_some());
    assert!(!metadata.versioning_config_xml.is_empty(), "object lock turns versioning on");
    assert!(metadata.versioning_config.is_some());

    // the encryption document of releases before the Go-compatible root element is rewritten
    let mut legacy_sse = BucketMetadata { name: BUCKET.into(), encryption_config_xml: sse_document().replace("ServerSideEncryptionConfiguration", "BucketSSEConfig").into_bytes(), ..Default::default() };
    legacy_sse.parse_all_configs(cfg).await.unwrap();
    assert!(legacy_sse.sse_config.is_some());
    assert!(String::from_utf8_lossy(&legacy_sse.encryption_config_xml).contains("ServerSideEncryptionConfiguration"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broken_document_of_any_kind_is_an_error() {
    let server = server_with_bucket("bmf-parse-broken").await;
    let cfg = server.app.host_ports();
    let broken: Vec<(&str, Box<dyn Fn(&mut BucketMetadata)>)> = vec![
        ("policy", Box::new(|metadata: &mut BucketMetadata| metadata.policy_config_json = b"{broken".to_vec())),
        ("notification", Box::new(|metadata: &mut BucketMetadata| metadata.notification_config_xml = b"<NotificationConfiguration>".to_vec())),
        ("lifecycle", Box::new(|metadata: &mut BucketMetadata| metadata.lifecycle_config_xml = b"<LifecycleConfiguration>".to_vec())),
        ("encryption", Box::new(|metadata: &mut BucketMetadata| metadata.encryption_config_xml = b"<x/>".to_vec())),
        ("tagging", Box::new(|metadata: &mut BucketMetadata| metadata.tagging_config_xml = b"<Tagging>".to_vec())),
        ("object lock", Box::new(|metadata: &mut BucketMetadata| metadata.object_lock_config_xml = b"<x/>".to_vec())),
        ("versioning", Box::new(|metadata: &mut BucketMetadata| metadata.versioning_config_xml = b"junk".to_vec())),
        ("quota", Box::new(|metadata: &mut BucketMetadata| metadata.quota_config_json = br#"{"quota":1,"quotatype":"fifo"}"#.to_vec())),
        ("replication", Box::new(|metadata: &mut BucketMetadata| metadata.replication_config_xml = b"<ReplicationConfiguration>".to_vec())),
        ("targets", Box::new(|metadata: &mut BucketMetadata| metadata.bucket_targets_config_json = b"junk".to_vec())),
    ];
    for (name, spoil) in broken {
        let mut metadata = BucketMetadata { name: BUCKET.into(), ..Default::default() };
        spoil(&mut metadata);
        assert!(metadata.parse_all_configs(cfg).await.is_err(), "{name}");
    }
}

/// The configuration files of older releases: (file name, content).
fn legacy_files() -> Vec<(&'static str, String)> {
    vec![
        (BUCKET_POLICY_CONFIG, POLICY_DOCUMENT.to_string()),
        (BUCKET_LIFECYCLE_CONFIG, lifecycle_document()),
        (BUCKET_SSE_CONFIG, sse_document()),
        (BUCKET_TAGGING_CONFIG, tagging_document()),
        (BUCKET_QUOTA_CONFIG_FILE, QUOTA_DOCUMENT.to_string()),
        (BUCKET_NOTIFICATION_CONFIG, format!(r#"<NotificationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"></NotificationConfiguration>"#)),
        (OBJECT_LOCK_CONFIG, lock_document()),
        (BUCKET_TARGETS_FILE, r#"{"Targets":[]}"#.to_string()),
        (LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE, LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG.to_string()),
        (BUCKET_REPLICATION_CONFIG, "<unreadable>".to_string()),
    ]
}

/// Puts the legacy configuration files of the test bucket into the system directory.
async fn store_legacy_files(server: &TestServer) {
    for (file, document) in &legacy_files() {
        put_system_file(server, &format!("{BUCKET_META_PREFIX}/{BUCKET}/{file}"), document.as_bytes()).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_configuration_files_of_older_releases_are_found_with_their_creation_time() {
    let server = server_with_bucket("bmf-legacy-found").await;
    let ctx = ctx();
    let objects = server.objects();
    store_legacy_files(&server).await;
    let mut metadata = BucketMetadata { name: BUCKET.into(), ..Default::default() };
    let found = metadata.get_all_legacy_configs(&ctx, &objects).await.unwrap();
    assert_eq!(found.len(), legacy_files().len());
    assert!(!metadata.created.is_zero(), "the creation of the bucket is the time of its oldest legacy file");

    // the legacy flag of the metadata itself counts as an object lock document
    let mut flagged = BucketMetadata { name: "flagged".into(), lock_enabled: true, ..Default::default() };
    let flagged_configs = flagged.get_all_legacy_configs(&ctx, &objects).await.unwrap();
    assert!(!flagged.lock_enabled && flagged_configs.contains_key(OBJECT_LOCK_CONFIG));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_configuration_files_of_older_releases_move_into_the_metadata_file() {
    let server = server_with_bucket("bmf-legacy").await;
    let ctx = ctx();
    let objects = server.objects();
    store_legacy_files(&server).await;
    let mut metadata = BucketMetadata { name: BUCKET.into(), ..Default::default() };
    let found = metadata.get_all_legacy_configs(&ctx, &objects).await.unwrap();

    metadata.apply_legacy_configs(&found);
    assert_eq!(metadata.policy_config_json, POLICY_DOCUMENT.as_bytes());
    assert_eq!(metadata.lifecycle_config_xml, lifecycle_document().as_bytes());
    assert_eq!(metadata.encryption_config_xml, sse_document().as_bytes());
    assert_eq!(metadata.tagging_config_xml, tagging_document().as_bytes());
    assert_eq!(metadata.quota_config_json, QUOTA_DOCUMENT.as_bytes());
    assert_eq!(metadata.replication_config_xml, b"<unreadable>");
    assert_eq!(metadata.bucket_targets_config_json, br#"{"Targets":[]}"#);
    assert_eq!(metadata.object_lock_config_xml, lock_document().as_bytes());
    assert_eq!(metadata.versioning_config_xml, ENABLED_BUCKET_VERSIONING_CONFIG.as_slice());
    assert!(!metadata.policy_config_updated_at.is_zero(), "the times follow the creation");
}

#[test]
fn the_object_lock_marker_file_counts_only_with_its_exact_content() {
    // other names are ignored
    let mut other = BucketMetadata::default();
    other.apply_legacy_configs(&HashMap::from([(LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE.to_string(), b"{}".to_vec()), ("unknown".to_string(), b"x".to_vec())]));
    assert!(other.object_lock_config_xml.is_empty());
    other.apply_legacy_configs(&HashMap::from([(LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG_FILE.to_string(), LEGACY_BUCKET_OBJECT_LOCK_ENABLED_CONFIG.as_bytes().to_vec())]));
    assert_eq!(other.object_lock_config_xml, ENABLED_BUCKET_OBJECT_LOCK_CONFIG.as_slice());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_load_converts_the_legacy_files_and_removes_them() {
    let server = server_with_bucket("bmf-convert").await;
    let ctx = ctx();
    let objects = server.objects();
    remove_metadata_file(&server, BUCKET).await;
    put_system_file(&server, &format!("{BUCKET_META_PREFIX}/{BUCKET}/{BUCKET_POLICY_CONFIG}"), POLICY_DOCUMENT.as_bytes()).await;
    put_system_file(&server, &format!("{BUCKET_META_PREFIX}/{BUCKET}/{BUCKET_TAGGING_CONFIG}"), tagging_document().as_bytes()).await;

    let loaded = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    assert!(loaded.policy_config.is_some() && loaded.tagging_config.is_some());
    let (stored, error) = read_bucket_metadata(&ctx, &objects, BUCKET).await;
    assert!(error.is_none(), "the metadata file was written: {error:?}");
    assert_eq!(stored.policy_config_json, POLICY_DOCUMENT.as_bytes());
    let again = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    assert!(again.tagging_config.is_some());
    let meta = objects.sys_dirs().meta().to_string();
    let legacy = objects.get_object_info(&ctx, &meta, &format!("{BUCKET_META_PREFIX}/{BUCKET}/{BUCKET_POLICY_CONFIG}"), ObjectOptions::default()).await;
    assert!(legacy.is_err(), "the legacy file is removed");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_load_that_holds_the_lock_converts_in_place_and_one_that_cannot_get_it_uses_the_legacy_files_in_memory() {
    let server = server_with_bucket("bmf-lock").await;
    let ctx = ctx();
    let objects = server.objects();
    remove_metadata_file(&server, BUCKET).await;
    put_system_file(&server, &format!("{BUCKET_META_PREFIX}/{BUCKET}/{BUCKET_POLICY_CONFIG}"), POLICY_DOCUMENT.as_bytes()).await;

    // another writer holds the lock for the whole wait of the migration
    let (held_ctx, release) = lock_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    assert!(bucket_metadata_lock_held(&held_ctx, BUCKET) && !bucket_metadata_lock_held(&held_ctx, "other") && !bucket_metadata_lock_held(&ctx, BUCKET));
    let in_memory = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    assert!(in_memory.policy_config.is_some(), "the legacy file is applied without being persisted");
    let (_, error) = read_bucket_metadata(&ctx, &objects, BUCKET).await;
    assert!(has_not_found(&error.unwrap()));
    release();

    // the holder of the lock converts in place
    let (held_ctx, release) = lock_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    let converted = load_bucket_metadata(server.app, &held_ctx, &objects, BUCKET).await.unwrap();
    release();
    assert!(converted.policy_config.is_some());
    assert!(read_bucket_metadata(&ctx, &objects, BUCKET).await.1.is_none());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_remote_targets_are_stored_encrypted_when_a_key_service_is_configured() {
    let server = server_with_bucket("bmf-targets").await;
    *server.app.cells.cfg.kms.write() = Some(builtin_kms());
    let sys = metadata_sys(&server);
    let ctx = ctx();

    sys.update(&ctx, BUCKET, BUCKET_TARGETS_FILE, br#"{"Targets":[]}"#.to_vec()).await.unwrap();
    let stored = sys.get_value(BUCKET).0;
    assert_ne!(stored.bucket_targets_config_json, br#"{"Targets":[]}"#, "the targets are not stored in the clear");
    assert!(!stored.bucket_targets_config_meta_json.is_empty());
    assert!(!stored.targets_need_encryption(server.app.host_ports()));
    assert_eq!(sys.get_bucket_targets_config(BUCKET).await.unwrap().targets.len(), 0);
    sys.reset();
    assert_eq!(sys.get_bucket_targets_config(BUCKET).await.unwrap().targets.len(), 0, "the encrypted targets are read back");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_targets_stored_in_the_clear_are_encrypted_by_the_next_load() {
    let server = server_with_bucket("bmf-targets-migrate").await;
    *server.app.cells.cfg.kms.write() = Some(builtin_kms());
    let ctx = ctx();
    let objects = server.objects();

    // targets that were stored in the clear before the key service was configured are encrypted by the next load
    let mut plain = new_bucket_metadata(BUCKET);
    plain.created = Timestamp::from_unix(1_600_000_000, 0).unwrap();
    plain.default_timestamps();
    plain.bucket_targets_config_json = br#"{"Targets":[]}"#.to_vec();
    assert!(plain.targets_need_encryption(server.app.host_ports()));
    put_system_file(&server, &metadata_file(BUCKET), &encoded_metadata(&plain)).await;
    let migrated = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    assert!(!migrated.bucket_targets_config_meta_json.is_empty());
    let (stored, error) = read_bucket_metadata(&ctx, &objects, BUCKET).await;
    assert!(error.is_none() && !stored.bucket_targets_config_meta_json.is_empty(), "the encrypted form was persisted");

    // the same while another writer holds the lock: the load goes on with what it has
    put_system_file(&server, &metadata_file(BUCKET), &encoded_metadata(&plain)).await;
    let (held_ctx, release) = lock_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    let unmigrated = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    release();
    drop(held_ctx);
    assert!(unmigrated.bucket_targets_config_meta_json.is_empty());

    // nothing to migrate when there are no targets or they are encrypted already
    let mut none = new_bucket_metadata(BUCKET);
    none.migrate_target_config(server.app.host_ports(), &ctx, &objects).await.unwrap();
    assert!(none.bucket_targets_config_json.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bucket_metadata_is_sealed_with_the_key_service_and_opened_only_for_its_own_bucket() {
    let server = server_with_bucket("bmf-seal").await;
    let cfg = server.app.host_ports();

    // without a key service the input passes through and nothing can be opened
    let (same, meta) = encrypt_bucket_metadata(server.app.host_ports(), server.app.host_ports(), BUCKET, b"secret", bucket_targets_kms_context(BUCKET)).await.unwrap();
    assert_eq!(same, b"secret");
    assert!(meta.is_empty());
    let opened = decrypt_bucket_metadata(cfg, b"x", BUCKET, &HashMap::new(), bucket_targets_kms_context(BUCKET)).await;
    assert!(s3lite_errkit::has(&opened.failure(), &EncryptionError::KMSNotConfigured));

    *server.app.cells.cfg.kms.write() = Some(builtin_kms());
    let (sealed, meta) = encrypt_bucket_metadata(server.app.host_ports(), server.app.host_ports(), BUCKET, b"secret", bucket_targets_kms_context(BUCKET)).await.unwrap();
    assert_ne!(sealed, b"secret");
    let metadata: HashMap<String, String> = serde_json::from_slice(&meta).unwrap();
    let opened = decrypt_bucket_metadata(cfg, &sealed, BUCKET, &metadata, bucket_targets_kms_context(BUCKET)).await.unwrap();
    assert_eq!(opened, b"secret");
    assert!(decrypt_bucket_metadata(cfg, &sealed, "another", &metadata, bucket_targets_kms_context("another")).await.is_err(), "the context binds the key to the bucket");
    assert!(decrypt_bucket_metadata(cfg, &sealed, BUCKET, &HashMap::new(), bucket_targets_kms_context(BUCKET)).await.is_err(), "without its metadata the key is not recoverable");
    assert!(decrypt_bucket_metadata(cfg, b"short", BUCKET, &metadata, bucket_targets_kms_context(BUCKET)).await.is_err(), "the data must be a sealed stream");
    let context = bucket_targets_kms_context(BUCKET);
    assert_eq!(context.0.get(BUCKET).map(String::as_str), Some(BUCKET));
    assert!(context.0.contains_key(BUCKET_TARGETS_FILE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_saved_metadata_is_read_back_by_a_fresh_load() {
    let server = server_with_bucket("bmf-save").await;
    let ctx = ctx();
    let objects = server.objects();
    let mut metadata = new_bucket_metadata(BUCKET);
    metadata.created = Timestamp::now();
    metadata.default_timestamps();
    metadata.tagging_config_xml = tagging_document().into_bytes();
    metadata.save(server.app.host_ports(), &ctx, &objects).await.unwrap();
    let loaded = load_bucket_metadata(server.app, &ctx, &objects, BUCKET).await.unwrap();
    assert_eq!(loaded.tagging_config.unwrap().count(), 1);
    // a configuration that does not parse cannot be saved
    metadata.policy_config_json = b"{broken".to_vec();
    assert!(metadata.save(server.app.host_ports(), &ctx, &objects).await.is_err());
}
