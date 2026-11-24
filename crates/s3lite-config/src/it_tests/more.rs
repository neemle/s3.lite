//! Edge paths of the model that the main suites do not reach: missing sub-systems, overlapping env prefixes, help
//! (de)serialization, parse helpers and small seams.
use crate::it_tests::common::{clean, env_with, kvs, MULTI, SECRETS};
use crate::internal::config::{self, api, compress, drive, storageclass as sc, Config, HelpKV, HelpKVS, KVS};
use std::collections::HashMap;
use std::time::Duration;

fn with(base: &KVS, pairs: &[(&str, &str)]) -> KVS {
    let mut k = base.clone();
    for (key, value) in pairs {
        k.set(key, value);
    }
    k
}

#[test]
fn api_object_max_versions_defaults_to_unlimited_when_unset() {
    let _e = clean();
    let cfg = api::lookup_config(&with(&api::DEFAULT_KVS, &[("object_max_versions", "")])).unwrap();
    assert_eq!(cfg.object_max_versions, i64::MAX);
}

#[test]
fn compress_empty_lists_keep_the_defaults_out_of_the_config() {
    let _e = clean();
    let cfg = compress::lookup_config(&with(&compress::DEFAULT_KVS, &[("enable", "on"), ("extensions", ""), ("mime_types", "")])).unwrap();
    assert!(cfg.enabled && cfg.extensions.is_empty() && cfg.mime_types.is_empty());
}

#[test]
fn drive_without_any_value_uses_thirty_seconds() {
    let _e = clean();
    let cfg = drive::lookup_config(&KVS::default()).unwrap();
    assert_eq!(cfg.max_timeout, Duration::from_secs(30));
    // a blank value is trimmed away by the env lookup and counts as unset
    let cfg = drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("max_timeout", "   ")])).unwrap();
    assert_eq!(cfg.max_timeout, Duration::from_secs(30));
}

#[test]
fn storage_class_defaults_without_settings() {
    let _e = clean();
    assert_eq!(sc::Config::default().inline_block(), 128 * 1024);
    let one = sc::lookup_config(&with(&sc::DEFAULT_KVS, &[("rrs", "")]), 1).unwrap();
    assert_eq!((one.standard.parity, one.rrs.parity), (0, 0), "a single drive has no parity at all");
    let eight = sc::lookup_config(&with(&sc::DEFAULT_KVS, &[("rrs", "")]), 8).unwrap();
    assert_eq!((eight.standard.parity, eight.rrs.parity), (4, 1));
    assert!(sc::validate_both_parities(0, 0, 0).is_ok());
}

#[test]
fn help_kvs_json_and_mutation() {
    let mut help: HelpKVS = serde_json::from_str(r#"[{"key":"a","type":"string","description":"d","optional":true,"multipleTargets":true}]"#).unwrap();
    assert_eq!(help.len(), 1);
    assert_eq!((help[0].key.as_str(), help[0].optional, help[0].multiple_targets), ("a", true, true));
    help.push(HelpKV { key: "b".into(), ..Default::default() });
    assert_eq!(help.lookup("b").0.key, "b");
    help[0].description = "changed".into();
    let json = serde_json::to_value(&help).unwrap();
    assert_eq!(json[0]["description"], "changed");
    assert_eq!(json[1]["optional"], false);
    let one: HelpKV = serde_json::from_str(r#"{"key":"k"}"#).unwrap();
    assert!(!one.optional && one.type_.is_empty());
}

#[test]
fn methods_on_a_config_without_the_sub_system() {
    let _e = clean();
    let cfg = Config::default();
    cfg.check_valid_keys("api", &[]).unwrap();
    assert_eq!(cfg.get_available_targets(MULTI).unwrap(), vec!["_"]);
    let info = cfg.get_subsys_info(MULTI, "", false).unwrap();
    assert_eq!(info.len(), 1);
    assert!(info[0].config.empty(), "no stored values for a sub-system the config lacks");
}

#[test]
fn env_targets_with_overlapping_prefixes_pick_the_longest_one() {
    let _e = env_with(&[
        ("S3LITE_NOTIFY_WEBHOOK_TOK_EXT_t1", "x"),
        ("S3LITE_NOTIFY_WEBHOOK_ZZ_LONG_t2", "y"),
        ("S3LITE_NOTIFY_WEBHOOK_ENDPOINT_", "empty target names are ignored"),
    ]);
    let targets = Config::default().get_available_targets(MULTI).unwrap();
    assert_eq!(targets, vec!["_", "t1", "t2"]);
}

#[test]
fn resolving_for_sub_systems_without_registered_defaults() {
    let _e = clean();
    let cfg = Config::default();
    // identity_ldap is resolvable but this crate registers no defaults for it
    assert_eq!(cfg.resolve_config_param("identity_ldap", "_", "server_addr", false).1, config::VALUE_SOURCE_ABSENT);
    let error = cfg.get_resolved_config_params("identity_ldap", "_", false).unwrap_err().to_string();
    assert!(error.contains("unknown subsystem"), "{error}");
    // a stored sub-system whose target is missing resolves to the default
    let mut cfg = Config::default();
    cfg.insert(SECRETS.into(), HashMap::from([("_".to_string(), kvs(&[("client_id", "x")]))]));
    let (value, source, _) = cfg.resolve_config_param(SECRETS, "other", "client_id", false);
    assert_eq!((value.as_str(), source), ("", config::VALUE_SOURCE_DEF));
}

#[test]
fn resolving_a_secret_that_was_set() {
    let _e = clean();
    let mut cfg = Config::default();
    cfg.insert(SECRETS.into(), HashMap::from([("_".to_string(), kvs(&[("client_secret", "s3cr3t")]))]));
    assert_eq!(cfg.resolve_config_param(SECRETS, "_", "client_secret", false).0, "s3cr3t");
    let (value, source, red) = cfg.resolve_config_param(SECRETS, "_", "client_secret", true);
    assert_eq!((value.as_str(), source, red), ("", config::VALUE_SOURCE_CFG, true));
}

/// A `config.json` written before the `lambda_webhook` sub-system was deleted still loads: the section is a stored one that
/// no sub-system of this release owns, `Merge` leaves it out (as it does for a section of a newer or downgraded release),
/// and the other sections keep their values.
#[test]
fn a_stored_config_with_the_deleted_lambda_webhook_sub_system_loads() {
    let _e = clean();
    let stored = br#"{
        "api": {"_": [{"key": "requests_max", "value": "77"}]},
        "lambda_webhook": {
            "_": [{"key": "enable", "value": "off"}, {"key": "endpoint", "value": ""}],
            "resize": [{"key": "enable", "value": "on"}, {"key": "endpoint", "value": "http://resize.example/lambda"}]
        },
        "subnet": {"_": null},
        "callhome": {"_": [{"key": "enable", "value": "off"}]}
    }"#;
    let loaded: Config = serde_json::from_slice(stored).unwrap();
    assert!(loaded.contains_key("lambda_webhook") && loaded.contains_key("callhome"));
    let merged = loaded.merge();
    for removed in ["lambda_webhook", "subnet", "callhome"] {
        assert!(!merged.contains_key(removed), "{removed} is no sub-system of this release");
    }
    assert_eq!(merged.kv("api", "_").get_value("requests_max"), "77");
    assert!(merged.contains_key("notify_webhook") && merged.contains_key("scanner"), "the missing sub-systems get their defaults");
}
