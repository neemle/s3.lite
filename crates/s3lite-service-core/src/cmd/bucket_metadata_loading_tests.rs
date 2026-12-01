use super::*;
use crate::cmd::memory_objects_tests::MemoryObjects;
use crate::internal::kms;
use s3lite_time::Timestamp;
use s3lite_types::cmd::StorageError;
use std::sync::atomic::Ordering;

const BUCKET: &str = "records";
const POLICY: &[u8] = br#"{
    "Version":"2012-10-17",
    "Statement":[{
        "Effect":"Allow",
        "Principal":{"AWS":["*"]},
        "Action":["s3:GetObject"],
        "Resource":["arn:aws:s3:::records/*"]
    }]
}"#;

fn legacy_policy() -> String {
    path_join(&[BUCKET_META_PREFIX, BUCKET, BUCKET_POLICY_CONFIG])
}

fn metadata_document() -> String {
    path_join(&[BUCKET_META_PREFIX, BUCKET, BUCKET_METADATA_FILE])
}

fn target_metadata() -> BucketMetadata {
    let targets = crate::admin_types::BucketTargets {
        targets: vec![crate::admin_types::BucketTarget {
            source_bucket: BUCKET.into(),
            target_bucket: "archive".into(),
            endpoint: "west.example.test:9000".into(),
            secure: true,
            ..Default::default()
        }],
    };
    BucketMetadata {
        name: BUCKET.into(),
        created: Timestamp::from_secs_nanos(1_700_000_000, 0),
        bucket_targets_config_json: serde_json::to_vec(&targets).unwrap(),
        ..Default::default()
    }
}

#[tokio::test]
async fn a_corrupt_stored_bucket_policy_is_reported_before_any_target_migration() {
    use s3lite_bucket_types::{BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION};
    let app = AppState::new();
    let store = Arc::new(MemoryObjects::new(BUCKET));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    let mut metadata = target_metadata();
    metadata.policy_config_json = br#"{"Statement": ["#.to_vec();
    let header = [BUCKET_METADATA_FORMAT.to_le_bytes(), BUCKET_METADATA_VERSION.to_le_bytes()].concat();
    let saved = metadata.encode_msg(header);
    store.set_document(&metadata_document(), saved.clone());
    app.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("metadata-key", &[42u8; 32]).unwrap())));

    let error = load_bucket_metadata_parse(&app, &Ctx::background(), &objects, BUCKET, true).await.err().unwrap();
    assert!(s3lite_errkit::find::<_, crate::pkg::policy::Error>(&error).is_some(), "{error}");
    assert!(store.lock_paths.lock().is_empty());
    assert_eq!(store.document(&metadata_document()).unwrap(), saved);
}

#[tokio::test]
async fn a_legacy_metadata_read_failure_keeps_the_document_for_the_next_load() {
    let app = AppState::new();
    let store = Arc::new(MemoryObjects::new(BUCKET));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    store.set_document(&legacy_policy(), POLICY.to_vec());
    store.failures_on_read.write().insert(legacy_policy(), StorageError::FileCorrupt);

    let error = load_bucket_metadata_parse(&app, &Ctx::background(), &objects, BUCKET, true).await.err().unwrap();
    assert!(s3lite_errkit::has(&error, &StorageError::FileCorrupt));
    assert_eq!(store.document(&legacy_policy()).unwrap(), POLICY);
    assert!(store.document(&metadata_document()).is_none());
    assert!(store.lock_paths.lock().is_empty());
}

#[tokio::test]
async fn a_failed_metadata_migration_does_not_replace_the_original_documents() {
    for legacy_file in [false, true] {
        let app = AppState::new();
        let store = Arc::new(MemoryObjects::new(BUCKET));
        let objects: Arc<dyn ObjectLayer> = store.clone();
        let ctx = Ctx::background();
        let original = if legacy_file {
            store.set_document(&legacy_policy(), POLICY.to_vec());
            legacy_policy()
        } else {
            target_metadata().save(app.host_ports(), &ctx, &objects).await.unwrap();
            app.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("metadata-key", &[42u8; 32]).unwrap())));
            metadata_document()
        };
        let expected = store.document(&original).unwrap();
        *store.failure_on_write.lock() = Some(StorageError::DiskFull);

        let error = load_bucket_metadata_parse(&app, &ctx, &objects, BUCKET, true).await.err().unwrap();
        assert!(s3lite_errkit::has(&error, &StorageError::DiskFull), "{error}");
        assert_eq!(store.document(&original).unwrap(), expected);
        assert_eq!(store.unlocked.load(Ordering::SeqCst), 1);
    }
}

#[tokio::test]
async fn a_new_bucket_without_legacy_files_keeps_empty_metadata_without_saving_a_migration() {
    let app = AppState::new();
    let store = Arc::new(MemoryObjects::new(BUCKET));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    let metadata = load_bucket_metadata_parse(&app, &Ctx::background(), &objects, BUCKET, false).await.unwrap();

    assert_eq!(metadata.name, BUCKET);
    assert!(metadata.policy_config_json.is_empty());
    assert!(store.document(&metadata_document()).is_none());
    assert!(store.lock_paths.lock().is_empty());
}

#[tokio::test]
async fn bucket_target_migration_keeps_its_live_configuration_when_the_metadata_lock_is_busy() {
    for lock_available in [false, true] {
        let app = AppState::new();
        let mut store = MemoryObjects::new(BUCKET);
        store.lock_available = lock_available;
        let store = Arc::new(store);
        let objects: Arc<dyn ObjectLayer> = store.clone();
        let ctx = Ctx::background();
        let mut metadata = target_metadata();
        metadata.save(app.host_ports(), &ctx, &objects).await.unwrap();
        let original = store.document(&metadata_document()).unwrap();
        app.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("metadata-key", &[42u8; 32]).unwrap())));

        let loaded = load_bucket_metadata_parse(&app, &ctx, &objects, BUCKET, true).await.unwrap();
        let targets = loaded.bucket_target_config.unwrap();
        assert_eq!(targets.targets[0].target_bucket, "archive");
        assert_eq!(!loaded.bucket_targets_config_meta_json.is_empty(), lock_available);
        assert_eq!(store.document(&metadata_document()).unwrap() != original, lock_available);
        assert_eq!(store.unlocked.load(Ordering::SeqCst), usize::from(lock_available));
    }
}

#[tokio::test]
async fn an_old_invalid_cors_document_leaves_the_other_bucket_metadata_available_for_repair() {
    use s3lite_bucket_types::{BUCKET_METADATA_FORMAT, BUCKET_METADATA_VERSION};

    let app = AppState::new();
    let store = Arc::new(MemoryObjects::new(BUCKET));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    let mut metadata = target_metadata();
    metadata.policy_config_json = POLICY.to_vec();
    // Older builds accepted this record before CORS validation rejected an empty rule.
    metadata.cors_config_xml = b"<CORSConfiguration><CORSRule/></CORSConfiguration>".to_vec();
    let mut header = Vec::new();
    header.extend_from_slice(&BUCKET_METADATA_FORMAT.to_le_bytes());
    header.extend_from_slice(&BUCKET_METADATA_VERSION.to_le_bytes());
    let saved = metadata.encode_msg(header);
    store.set_document(&metadata_document(), saved.clone());
    app.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("metadata-key", &[42u8; 32]).unwrap())));

    let loaded = load_bucket_metadata_parse(&app, &Ctx::background(), &objects, BUCKET, true).await.unwrap();
    assert!(loaded.cors_config_err.is_some());
    assert!(loaded.policy_config.is_some());
    assert!(loaded.bucket_targets_config_meta_json.is_empty());
    assert_eq!(store.document(&metadata_document()).unwrap(), saved);
    assert!(store.lock_paths.lock().is_empty());
}

#[tokio::test]
async fn malformed_bucket_metadata_is_reported_without_trying_to_migrate_older_config_files() {
    let app = AppState::new();
    let store = Arc::new(MemoryObjects::new(BUCKET));
    let objects: Arc<dyn ObjectLayer> = store.clone();
    store.set_document(&metadata_document(), Vec::from(b"partial write"));
    store.set_document(&legacy_policy(), POLICY.to_vec());

    let error = load_bucket_metadata_parse(&app, &Ctx::background(), &objects, BUCKET, true).await.err().unwrap();
    assert!(error.to_string().contains("unknown format"));
    assert!(store.lock_paths.lock().is_empty());
}

#[tokio::test]
async fn loading_a_legacy_bucket_policy_persists_the_metadata_under_the_bucket_lock() {
    let app = AppState::new();
    let store = Arc::new(MemoryObjects::new(BUCKET));
    store.set_document(&legacy_policy(), POLICY.to_vec());
    let object_api: Arc<dyn ObjectLayer> = store.clone();
    let ctx = Ctx::background();
    let lock_calls = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let observed = lock_calls.clone();
    app.buckets
        .lock_bucket_metadata_acquire_hook
        .store(Some(Arc::new(Box::new(move |bucket| {
            observed.lock().push(bucket.to_owned());
        }))));

    let metadata = load_bucket_metadata_parse(&app, &ctx, &object_api, BUCKET, true)
        .await
        .unwrap();

    assert_eq!(metadata.name, BUCKET);
    assert_eq!(metadata.policy_config_json, POLICY);
    assert!(metadata.policy_config.is_some());
    assert!(store.document(&metadata_document()).is_some());
    assert!(store.document(&legacy_policy()).is_none());
    assert_eq!(store.unlocked.load(Ordering::SeqCst), 1);
    assert_eq!(
        *store.lock_paths.lock(),
        [path_join(&[BUCKET_META_PREFIX, BUCKET, "metadata.lock"])]
    );
    assert_eq!(*lock_calls.lock(), [BUCKET]);

    let reread = load_bucket_metadata_parse(&app, &ctx, &object_api, BUCKET, true)
        .await
        .unwrap();
    assert_eq!(reread.policy_config_json, POLICY);
    assert_eq!(store.unlocked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_busy_metadata_lock_keeps_the_legacy_policy_available_to_the_reader() {
    let app = AppState::new();
    let mut store = MemoryObjects::new(BUCKET);
    store.lock_available = false;
    let store = Arc::new(store);
    store.set_document(&legacy_policy(), POLICY.to_vec());
    let object_api: Arc<dyn ObjectLayer> = store.clone();

    let metadata = load_bucket_metadata_parse(&app, &Ctx::background(), &object_api, BUCKET, true)
        .await
        .unwrap();

    assert_eq!(metadata.policy_config_json, POLICY);
    assert!(store.document(&metadata_document()).is_none());
    assert!(store.document(&legacy_policy()).is_some());
    assert_eq!(store.unlocked.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn metadata_migration_rechecks_that_the_bucket_still_exists_after_taking_the_lock() {
    let app = AppState::new();
    let mut store = MemoryObjects::new(BUCKET);
    store.bucket_exists = false;
    let store = Arc::new(store);
    store.set_document(&legacy_policy(), POLICY.to_vec());
    let object_api: Arc<dyn ObjectLayer> = store.clone();

    let result = load_bucket_metadata_parse(&app, &Ctx::background(), &object_api, BUCKET, false).await;

    assert!(result.is_err_and(|error| s3lite_types::cmd::is_err_bucket_not_found(&error)));
    assert_eq!(store.unlocked.load(Ordering::SeqCst), 1);
    assert!(store.document(&metadata_document()).is_none());
}

#[tokio::test]
async fn metadata_updates_carry_the_bucket_lock_in_their_context_until_release() {
    let app = AppState::new();
    let storage = Arc::new(MemoryObjects::new(BUCKET));
    let objects: Arc<dyn ObjectLayer> = storage.clone();
    let ctx = Ctx::background();

    let (locked, unlock) = lock_bucket_metadata(&app, &ctx, &objects, BUCKET).await.unwrap();
    assert!(bucket_metadata_lock_held(&locked, BUCKET));
    assert!(!bucket_metadata_lock_held(&locked, "another-bucket"));
    assert!(!bucket_metadata_lock_held(&ctx, BUCKET));
    unlock();
    assert_eq!(storage.unlocked.load(Ordering::SeqCst), 1);
}
