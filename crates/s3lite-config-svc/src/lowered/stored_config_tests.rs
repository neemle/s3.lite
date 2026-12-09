//! What a save keeps of the configuration stored before, and what it leaves out, on a volume of another vendor.
#![warn(unused_must_use)]
use super::*;
use crate::cmd::{AppState, HostPorts};
use crate::config_storage_fixture_tests::ConfigObjects;
use crate::lowered::{open_stored, save_config_data_for};
use crate::{SYS_CONFIG_FILE, SYS_CONFIG_PREFIX, save_server_config_with};
use s3lite_crypto::internal::kms;
use s3lite_ctx::Ctx;
use s3lite_types::cmd::StorageError;
use serde_json::{Value, json};
use std::sync::Arc;

#[path = "../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;

async fn save_compat(state: HostPorts<'_>, store: &ConfigObjects, config: &Value) -> anyhow::Result<()> {
    let compat = vendor_fixture::compat_vendor();
    save_config_data_for(&compat, state, &Ctx::background(), store, Ok(serde_json::to_vec(config).unwrap())).await
}

#[tokio::test]
async fn a_save_keeps_the_settings_of_sub_systems_this_server_does_not_have() {
    let state = AppState::new();
    let store = ConfigObjects::default();
    let config_file = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    let unknown = json!({"_": [{"key": "proxy", "value": "http://127.0.0.1:3128"}]});
    // what another server left on the volume, as it wrote it
    store.insert(&config_file, serde_json::to_vec(&json!({"subnet": unknown})).unwrap(), std::time::UNIX_EPOCH);
    let after = json!({"site": {"_": [{"key": "name", "value": "new"}]}});

    save_compat(state.host_ports(), &store, &after).await.unwrap();
    let stored: Value = serde_json::from_slice(&store.bytes(&config_file).unwrap()).unwrap();
    assert_eq!(stored, json!({"site": after["site"], "subnet": unknown}));

    // the same through a sealed file
    state.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("config-key", &[17; 32]).unwrap())));
    save_compat(state.host_ports(), &store, &after).await.unwrap();
    save_compat(state.host_ports(), &store, &after).await.unwrap();
    let sealed = store.bytes(&config_file).unwrap();
    let plain = open_stored(state.host_ports(), &store, &config_file, sealed).await.expect("the file is sealed with the KMS");
    assert_eq!(serde_json::from_slice::<Value>(&plain).unwrap(), json!({"site": after["site"], "subnet": unknown}));
}

#[tokio::test]
async fn a_save_to_a_volume_with_no_configuration_yet_writes_it_as_given() {
    let state = AppState::new();
    let store = ConfigObjects::default();
    let given = json!({"site": {"_": [{"key": "name", "value": "first"}]}});

    save_compat(state.host_ports(), &store, &given).await.unwrap();
    let stored: Value = serde_json::from_slice(&store.bytes(&format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")).unwrap()).unwrap();
    assert_eq!(stored, given);
}

#[tokio::test]
async fn a_volume_of_our_own_stores_what_it_is_given_without_reading_first() {
    let state = AppState::new();
    let mut store = ConfigObjects::default();
    store.read_failure = Some(StorageError::FaultyDisk);
    let given = json!({"identity_ldap": {"_": [{"key": "sts_trusted_proxies", "value": ""}]}});

    save_server_config_with(state.host_ports(), &Ctx::background(), &store, &given).await.unwrap();
    let stored: Value = serde_json::from_slice(&store.bytes(&format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")).unwrap()).unwrap();
    assert_eq!(stored, given);
}

#[tokio::test]
async fn a_save_that_cannot_read_what_another_server_stored_writes_nothing() {
    let state = AppState::new();
    let mut store = ConfigObjects::default();
    store.read_failure = Some(StorageError::FaultyDisk);

    save_compat(state.host_ports(), &store, &json!({})).await.unwrap_err();
    assert_eq!(store.bytes(&format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")), None);
}

#[tokio::test]
async fn a_stored_file_this_server_cannot_open_yields_nothing() {
    let state = AppState::new();
    let store = ConfigObjects::default();
    let sealed = vec![0xff, 0xfe, 0x00];

    assert_eq!(open_stored(state.host_ports(), &store, "config.json", sealed.clone()).await, None, "no KMS");
    state.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("config-key", &[17; 32]).unwrap())));
    assert_eq!(open_stored(state.host_ports(), &store, "config.json", sealed).await, None, "not sealed with this KMS");
}

#[test]
fn what_is_not_a_configuration_is_left_as_it_is() {
    let without_own_keys = serde_json::to_vec(&json!({"site": {"_": []}})).unwrap();

    assert_eq!(stored_form(b"[]".to_vec(), None), b"[]");
    assert_eq!(stored_form(without_own_keys.clone(), Some(b"not json")), without_own_keys);
    let given = serde_json::to_vec(&json!({"subnet": {"_": []}})).unwrap();
    assert_eq!(stored_form(given.clone(), Some(br#"{"subnet":{}}"#)), given, "what the new configuration says wins");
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

    let stored: Value = serde_json::from_slice(&stored_form(kvs(""), None)).unwrap();
    assert_eq!(stored, json!({"identity_ldap": {"_": [{"key": "server_addr", "value": ""}]}}));
    assert_eq!(stored_form(kvs("10.0.0.0/8"), None), kvs("10.0.0.0/8"), "a value somebody set is not lost");
}
