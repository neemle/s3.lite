//! What a save keeps of the configuration stored before, and what it leaves out on a volume of another vendor.
#![warn(unused_must_use)]
use super::*;
use crate::cmd::AppState;
use crate::config_storage_fixture_tests::ConfigObjects;
use crate::lowered::open_stored;
use crate::{SYS_CONFIG_FILE, SYS_CONFIG_PREFIX, save_server_config_with};
use s3lite_crypto::internal::kms;
use s3lite_ctx::Ctx;
use serde_json::json;
use std::sync::Arc;

#[path = "../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;

#[tokio::test]
async fn a_save_keeps_the_settings_of_sub_systems_this_server_does_not_have() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let store = ConfigObjects::default();
    let config_file = format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}");
    let unknown = json!({"_": [{"key": "proxy", "value": "http://127.0.0.1:3128"}]});
    // what another server left on the volume, as it wrote it
    store.insert(&config_file, serde_json::to_vec(&json!({"subnet": unknown})).unwrap(), std::time::UNIX_EPOCH);
    let after = json!({"site": {"_": [{"key": "name", "value": "new"}]}});

    save_server_config_with(state.host_ports(), &ctx, &store, &after).await.unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&store.bytes(&config_file).unwrap()).unwrap();
    assert_eq!(stored, json!({"site": after["site"], "subnet": unknown}));

    // the same through a sealed file
    state.cells.cfg.kms.svc_set(Some(Arc::from(kms::new_builtin("config-key", &[17; 32]).unwrap())));
    save_server_config_with(state.host_ports(), &ctx, &store, &after).await.unwrap();
    save_server_config_with(state.host_ports(), &ctx, &store, &after).await.unwrap();
    let sealed = store.bytes(&config_file).unwrap();
    let plain = open_stored(state.host_ports(), &store, &config_file, sealed).await.expect("the file is sealed with the KMS");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&plain).unwrap(), json!({"site": after["site"], "subnet": unknown}));
}

#[test]
fn an_own_key_without_a_value_is_not_written_to_a_volume_of_another_vendor() {
    let kvs = |proxies: &str| {
        serde_json::to_vec(&json!({"identity_ldap": {"_": [
            {"key": "server_addr", "value": ""},
            {"key": "sts_trusted_proxies", "value": proxies},
        ]}}))
        .unwrap()
    };
    let compat = vendor_fixture::compat_vendor();

    let stored: serde_json::Value = serde_json::from_slice(&stored_form(kvs(""), None, &compat)).unwrap();
    assert_eq!(stored, json!({"identity_ldap": {"_": [{"key": "server_addr", "value": ""}]}}));
    assert_eq!(stored_form(kvs("10.0.0.0/8"), None, &compat), kvs("10.0.0.0/8"), "a value somebody set is not lost");
    assert_eq!(stored_form(kvs(""), None, &Vendor::default()), kvs(""), "our own volumes keep every key");
}
