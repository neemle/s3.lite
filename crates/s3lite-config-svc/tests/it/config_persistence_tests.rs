use s3lite_config_svc::cmd::{AppState, AuthCtx};
use crate::config_storage_fixture_tests::ConfigObjects;
use s3lite_config_svc::internal::config;
use s3lite_config_svc::{
    SYS_CONFIG_FILE, SYS_CONFIG_HISTORY_PREFIX, SYS_CONFIG_PREFIX, del_server_config_history,
    list_server_config_history, read_server_config_history, read_server_config_with,
    save_server_config_history_with, save_server_config_with,
};
use s3lite_crypto::internal::kms;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::StorageError;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

#[tokio::test]
async fn history_lists_metadata_in_time_order_and_skips_unreadable_entries_when_loading_data() {
    let state = AppState::new();
    let auth = AuthCtx::of(&state);
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    store.insert(&format!("{SYS_CONFIG_HISTORY_PREFIX}/a.kv"), b"api requests_max=7".to_vec(), UNIX_EPOCH + Duration::from_secs(2));
    store.insert(&format!("{SYS_CONFIG_HISTORY_PREFIX}/b.kv"), Vec::new(), UNIX_EPOCH);
    store.insert(&format!("{SYS_CONFIG_HISTORY_PREFIX}/c.kv"), b"api requests_max=4".to_vec(), UNIX_EPOCH + Duration::from_secs(1));
    store.insert(&format!("{SYS_CONFIG_HISTORY_PREFIX}/d.kv"), vec![255, 0], UNIX_EPOCH + Duration::from_secs(3));

    let metadata = list_server_config_history(&auth, &ctx, &store, false, -1).await.unwrap();
    let sorted_ids: Vec<_> = metadata.iter().map(|entry| entry.restore_id.as_str()).collect();
    assert_eq!(sorted_ids, ["b", "c", "a", "d"]);
    assert!(metadata.iter().all(|entry| entry.data.is_empty()));

    let history = list_server_config_history(&auth, &ctx, &store, true, -1).await.unwrap();
    let changes: Vec<_> = history.iter().map(|entry| (entry.restore_id.as_str(), entry.data.as_str())).collect();
    assert_eq!(changes, [("c", "api requests_max=4"), ("a", "api requests_max=7")]);

    let first = list_server_config_history(&auth, &ctx, &store, true, 1).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].restore_id, "a");

    let ctx = ctx.child();
    ctx.cancel();
    assert!(list_server_config_history(&auth, &ctx, &store, true, -1).await.is_err());
}

#[tokio::test]
async fn stored_history_round_trips_with_and_without_encryption_and_can_be_deleted() {
    let state = AppState::new();
    let auth = AuthCtx::of(&state);
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    let content = b"api requests_max=10";
    save_server_config_history_with(state.host_ports(), &ctx, &store, content.to_vec()).await.unwrap();
    let plain = list_server_config_history(&auth, &ctx, &store, true, -1).await.unwrap();
    assert_eq!(plain.len(), 1);
    let plain_id = &plain[0].restore_id;
    assert_eq!(read_server_config_history(&auth, &ctx, &store, plain_id).await.unwrap(), content);
    del_server_config_history(&ctx, &store, plain_id).await.unwrap();
    assert!(read_server_config_history(&auth, &ctx, &store, plain_id).await.is_err());

    state.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("config-key", &std::process::id().to_le_bytes().repeat(8)).unwrap())));
    save_server_config_history_with(state.host_ports(), &ctx, &store, content.to_vec()).await.unwrap();
    let entries = list_server_config_history(&auth, &ctx, &store, false, -1).await.unwrap();
    assert_eq!(entries.len(), 1);
    let encrypted_id = &entries[0].restore_id;
    let bytes = store.bytes(&format!("{SYS_CONFIG_HISTORY_PREFIX}/{encrypted_id}.kv")).unwrap();
    assert_ne!(bytes, content);
    assert_eq!(read_server_config_history(&auth, &ctx, &store, encrypted_id).await.unwrap(), content);
}

#[tokio::test]
async fn history_writes_and_deletes_preserve_storage_failures() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let mut store = ConfigObjects::default();
    store.write_failure = Some(StorageError::DiskFull);
    store.delete_failure = Some(StorageError::DiskAccessDenied);

    let save = save_server_config_history_with(state.host_ports(), &ctx, &store, b"api".to_vec()).await.unwrap_err();
    assert!(s3lite_errkit::has(&save, &StorageError::DiskFull));
    let delete = del_server_config_history(&ctx, &store, "a").await.unwrap_err();
    assert!(s3lite_errkit::has(&delete, &StorageError::DiskAccessDenied));
}

#[tokio::test]
async fn stored_server_config_merges_defaults_after_plain_or_encrypted_reading() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    let config_file = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    let content = serde_json::json!({"site":{"_":[{"key":"name","value":"region-one"}]}});
    let inline = read_server_config_with(&state, &ctx, &store, &serde_json::to_vec(&content).unwrap()).await.unwrap();
    assert_eq!(inline.kv(config::SITE_SUB_SYS, config::DEFAULT).get_value("name"), "region-one");
    save_server_config_with(&AuthCtx::of(&state), &ctx, &store, &content).await.unwrap();
    let plain = store.bytes(&config_file).unwrap();
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&plain).unwrap(), content);
    let loaded = read_server_config_with(&state, &ctx, &store, &[]).await.unwrap();
    assert_eq!(loaded.kv(config::SITE_SUB_SYS, config::DEFAULT), inline.kv(config::SITE_SUB_SYS, config::DEFAULT));

    state.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("config-key", &std::process::id().to_le_bytes().repeat(8)).unwrap())));
    save_server_config_with(&AuthCtx::of(&state), &ctx, &store, &content).await.unwrap();
    assert_ne!(store.bytes(&config_file).unwrap(), plain);
    let loaded = read_server_config_with(&state, &ctx, &store, &[]).await.unwrap();
    assert_eq!(loaded.kv(config::SITE_SUB_SYS, config::DEFAULT), inline.kv(config::SITE_SUB_SYS, config::DEFAULT));
}

#[tokio::test]
async fn server_config_reads_use_defaults_only_for_missing_objects_and_report_other_failures() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let mut store = ConfigObjects::default();
    read_server_config_with(&state, &ctx, &store, &[]).await.unwrap();
    let config_file = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    store.insert(&config_file, vec![255, 0], UNIX_EPOCH);
    assert!(read_server_config_with(&state, &ctx, &store, &[]).await.is_err());
    assert!(read_server_config_with(&state, &ctx, &store, b"invalid json").await.is_err());

    store.read_failure = Some(StorageError::FaultyDisk);
    let error = read_server_config_with(&state, &ctx, &store, &[]).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &StorageError::FaultyDisk));
}

#[tokio::test]
async fn invalid_json_keys_or_an_unavailable_encryption_key_leave_config_unwritten() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    let path = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    let unsupported_json_key = std::collections::BTreeMap::from([((1, 2), "value")]);
    assert!(save_server_config_with(&AuthCtx::of(&state), &ctx, &store, &unsupported_json_key).await.is_err());
    assert!(store.bytes(&path).is_none());

    let mut key_store = kms::new_builtin("available", &std::process::id().to_le_bytes().repeat(8)).unwrap();
    key_store.default_key = "deleted-key".into();
    state.cells.cfg.kms.svc_set(Some(Arc::from(key_store)));
    let error = save_server_config_with(&AuthCtx::of(&state), &ctx, &store, &config::Config::default()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &kms::ERR_KEY_NOT_FOUND));
    let error = save_server_config_history_with(state.host_ports(), &ctx, &store, b"api".to_vec()).await.unwrap_err();
    assert!(s3lite_errkit::has(&error, &kms::ERR_KEY_NOT_FOUND));
    let entries = list_server_config_history(&AuthCtx::of(&state), &ctx, &store, false, -1).await.unwrap();
    assert!(entries.is_empty());
    assert!(store.bytes(&path).is_none());
}
