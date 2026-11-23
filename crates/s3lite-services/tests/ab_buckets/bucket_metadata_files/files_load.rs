use crate::common::*;
use crate::prelude::*;
use s3lite_services::internal::kms;
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use crate::bucket_metadata_files::metadata_bucket::{builtin_kms, has_not_found, store_legacy_files};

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
