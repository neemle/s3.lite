use crate::common::*;
use crate::prelude::*;
use s3lite_services::internal::kms;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) fn builtin_kms() -> Arc<kms::KMS> {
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

pub(super) fn has_not_found(error: &Error) -> bool {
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
pub(super) async fn store_legacy_files(server: &TestServer) {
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
