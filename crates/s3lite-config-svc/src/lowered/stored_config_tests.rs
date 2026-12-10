//! What a save keeps of the configuration stored before, and what it leaves out, on a volume of another vendor.
#![warn(unused_must_use)]
use super::*;
use crate::cmd::{AppState, AuthCtx, ConfigApplier};
use crate::config_storage_fixture_tests::ConfigObjects;
use crate::cmd::decrypt_data_with;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use crate::{SYS_CONFIG_FILE, SYS_CONFIG_PREFIX, read_server_config_and_stored, save_server_config_after_read, save_server_config_with};
use s3lite_crypto::internal::kms;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::StorageError;
use serde_json::{Value, json};
use std::sync::Arc;

#[path = "../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;

/// The system volume of the compatibility profile: one that another server holds too.
fn compat_volume() -> SysDirs {
    SysDirs::for_vendor(&vendor_fixture::compat_vendor())
}

/// A store on that volume.
fn compat_store() -> ConfigObjects {
    let mut store = ConfigObjects::default();
    store.sys = compat_volume();
    store
}

/// A save to a volume of the compatibility profile.
async fn save_compat(state: &AppState, store: &ConfigObjects, config: &Value) -> anyhow::Result<()> {
    save_server_config_with(&AuthCtx::of(state), &Ctx::background(), store, config).await
}

#[tokio::test]
async fn a_save_keeps_the_settings_of_sub_systems_this_server_does_not_have() {
    let state = AppState::new();
    state.cells.rt.set_sys_dirs(compat_volume()).unwrap();
    let store = compat_store();
    let config_file = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    let unknown = json!({"_": [{"key": "proxy", "value": "http://127.0.0.1:3128"}]});
    // what another server left on the volume, as it wrote it
    store.insert(&config_file, serde_json::to_vec(&json!({"subnet": unknown})).unwrap(), std::time::UNIX_EPOCH);
    let after = json!({"site": {"_": [{"key": "name", "value": "new"}]}});

    save_compat(&state, &store, &after).await.unwrap();
    let stored: Value = serde_json::from_slice(&store.bytes(&config_file).unwrap()).unwrap();
    assert_eq!(stored, json!({"site": after["site"], "subnet": unknown}));

    // the same through a sealed file
    state.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("config-key", &[17; 32]).unwrap())));
    save_compat(&state, &store, &after).await.unwrap();
    save_compat(&state, &store, &after).await.unwrap();
    let sealed = store.bytes(&config_file).unwrap();
    let plain = decrypt_data_with(&AuthCtx::of(&state), &Ctx::background(), &sealed, &config_file).await.expect("the file is sealed with the KMS");
    assert_eq!(serde_json::from_slice::<Value>(&plain).unwrap(), json!({"site": after["site"], "subnet": unknown}));
}

#[tokio::test]
async fn a_save_to_a_volume_with_no_configuration_yet_writes_it_as_given() {
    let state = AppState::new();
    let store = compat_store();
    let given = json!({"site": {"_": [{"key": "name", "value": "first"}]}});

    save_compat(&state, &store, &given).await.unwrap();
    let stored: Value = serde_json::from_slice(&store.bytes(&format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")).unwrap()).unwrap();
    assert_eq!(stored, given);
}

#[tokio::test]
async fn a_first_save_to_such_a_volume_leaves_out_a_key_of_our_own_without_a_value() {
    let state = AppState::new();
    let store = compat_store();
    let given = json!({"identity_ldap": {"_": [{"key": "sts_trusted_proxies", "value": ""}]}, "site": {"_": []}});

    save_compat(&state, &store, &given).await.unwrap();
    let stored: Value = serde_json::from_slice(&store.bytes(&format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")).unwrap()).unwrap();
    assert_eq!(stored, json!({"identity_ldap": {"_": []}, "site": {"_": []}}), "the original refuses the key");
}

#[tokio::test]
async fn a_volume_of_our_own_stores_what_it_is_given_without_reading_first() {
    let state = AppState::new();
    let mut store = ConfigObjects::default();
    store.read_failure = Some(StorageError::FaultyDisk);
    let given = json!({"identity_ldap": {"_": [{"key": "sts_trusted_proxies", "value": ""}]}});

    save_server_config_with(&AuthCtx::of(&state), &Ctx::background(), &store, &given).await.unwrap();
    let stored: Value = serde_json::from_slice(&store.bytes(&format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")).unwrap()).unwrap();
    assert_eq!(stored, given);
}

#[tokio::test]
async fn a_save_that_cannot_read_what_another_server_stored_writes_nothing() {
    let state = AppState::new();
    let mut store = compat_store();
    store.read_failure = Some(StorageError::FaultyDisk);

    save_compat(&state, &store, &json!({})).await.unwrap_err();
    assert_eq!(store.bytes(&format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")), None);
}

#[tokio::test]
async fn a_stored_file_this_server_cannot_open_stops_the_save() {
    let state = AppState::new();
    state.cells.rt.set_sys_dirs(compat_volume()).unwrap();
    let store = compat_store();
    let config_file = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    let sealed = vec![0xff, 0xfe, 0x00];
    store.insert(&config_file, sealed.clone(), std::time::UNIX_EPOCH);

    save_compat(&state, &store, &json!({})).await.unwrap_err();
    state.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("config-key", &[17; 32]).unwrap())));
    save_compat(&state, &store, &json!({})).await.unwrap_err();
    assert_eq!(store.bytes(&config_file), Some(sealed), "what is stored stays as it is");

    // a stored file that opens but is no configuration
    store.insert(&config_file, b"not json".to_vec(), std::time::UNIX_EPOCH);
    save_compat(&state, &store, &json!({})).await.unwrap_err();
    store.insert(&config_file, b"[]".to_vec(), std::time::UNIX_EPOCH);
    save_compat(&state, &store, &json!({})).await.unwrap_err();
    assert_eq!(store.bytes(&config_file), Some(b"[]".to_vec()));
}

#[tokio::test]
async fn an_empty_stored_configuration_is_not_taken_for_none_and_stops_the_save() {
    let state = AppState::new();
    let store = compat_store();
    let config_file = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    store.insert(&config_file, Vec::new(), std::time::UNIX_EPOCH);

    let error = save_compat(&state, &store, &json!({"site": {"_": []}})).await.unwrap_err().to_string();
    assert!(error.contains("is empty"), "{error}");
    assert_eq!(store.bytes(&config_file), Some(Vec::new()), "what is stored stays as it is");
}

#[tokio::test]
async fn a_save_after_a_read_does_not_read_the_stored_configuration_again() {
    let state = AppState::new();
    let mut store = compat_store();
    let config_file = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    store.insert(&config_file, serde_json::to_vec(&json!({"subnet": {"_": [{"key": "proxy", "value": "http://127.0.0.1:3128"}]}})).unwrap(), std::time::UNIX_EPOCH);
    let ctx = Ctx::background();

    let (config, read) = read_server_config_and_stored(&ConfigApplier::new(&state), &ctx, &store, &[]).await.unwrap();
    let read = read.expect("the stored configuration, opened");
    assert_eq!(serde_json::from_slice::<Value>(&read).unwrap()["subnet"]["_"][0]["key"], "proxy");

    // any attempt to read it again fails: the one read stands for it
    store.read_failure = Some(StorageError::FaultyDisk);
    save_server_config_after_read(&AuthCtx::of(&state), &ctx, &store, &config, Some(&read)).await.unwrap();
    let stored: Value = serde_json::from_slice(&store.bytes(&config_file).unwrap()).unwrap();
    assert_eq!(stored["subnet"]["_"][0]["value"], "http://127.0.0.1:3128", "what another server stored is kept");
    save_server_config_after_read(&AuthCtx::of(&state), &ctx, &store, &config, None).await.unwrap_err();
    save_server_config_after_read(&AuthCtx::of(&state), &ctx, &store, &config, Some(b"[]")).await.unwrap_err();

    // nothing is read when there is nothing stored, or when the document is given
    let (_, none) = read_server_config_and_stored(&ConfigApplier::new(&state), &ctx, &compat_store(), &[]).await.unwrap();
    assert!(none.is_none());
    let (_, given) = read_server_config_and_stored(&ConfigApplier::new(&state), &ctx, &store, b"{}").await.unwrap();
    assert!(given.is_none());
}

#[tokio::test]
async fn native_fallback_config_save_skips_the_read() {
    let state = AppState::new();
    let mut store = ConfigObjects::default();
    let sys = s3lite_ports::ports::object::ObjectLayer::sys_dirs(&store);
    assert_eq!(sys.meta(), ".s3lite.sys");

    // Any attempted read fails. A write to the native volume still succeeds.
    store.read_failure = Some(StorageError::FaultyDisk);
    let config = json!({"site": {"_": [{"key": "name", "value": "fixture"}]}});
    save_compat(&state, &store, &config).await.expect("saving to the native volume must skip the read");
}

#[test]
fn what_is_not_a_configuration_is_left_as_it_is() {
    let without_own_keys = serde_json::to_vec(&json!({"site": {"_": []}})).unwrap();

    assert_eq!(stored_form(b"[]".to_vec(), b"{}").unwrap(), b"[]");
    assert_eq!(stored_form(without_own_keys.clone(), b"{}").unwrap(), without_own_keys);
    stored_form(without_own_keys.clone(), b"not json").unwrap_err();
    let given = serde_json::to_vec(&json!({"subnet": {"_": []}})).unwrap();
    assert_eq!(stored_form(given.clone(), br#"{"subnet":{}}"#).unwrap(), given, "what the new configuration says wins");
}

#[test]
fn an_own_key_without_a_value_is_not_written() {
    let kvs = |proxies: &str| {
        serde_json::to_vec(&json!({"identity_ldap": {"_": [
            {"key": "server_addr", "value": ""},
            {"key": "sts_trusted_proxies", "value": proxies},
        ]}}))
        .unwrap()
    };

    let stored: Value = serde_json::from_slice(&stored_form(kvs(""), b"{}").unwrap()).unwrap();
    assert_eq!(stored, json!({"identity_ldap": {"_": [{"key": "server_addr", "value": ""}]}}));
    assert_eq!(stored_form(kvs("10.0.0.0/8"), b"{}").unwrap(), kvs("10.0.0.0/8"), "a value somebody set is not lost");
}
