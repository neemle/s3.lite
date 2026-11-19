//! Edge paths of the model that the main suites do not reach: missing sub-systems, overlapping env prefixes, help
//! (de)serialization, parse helpers and small seams.
use crate::common::{clean, env_with, kvs, MULTI, SECRETS};
use s3lite_config::internal::config::{self, api, compress, drive, storageclass as sc, Config, HelpKV, HelpKVS, KVS};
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
    let config = api::lookup_config(&with(&api::DEFAULT_KVS, &[("object_max_versions", "")])).unwrap();
    assert_eq!(config.object_max_versions, i64::MAX);
}

#[test]
fn compress_empty_lists_keep_the_defaults_out_of_the_config() {
    let _e = clean();
    let config = compress::lookup_config(&with(&compress::DEFAULT_KVS, &[("enable", "on"), ("extensions", ""), ("mime_types", "")])).unwrap();
    assert!(config.enabled && config.extensions.is_empty() && config.mime_types.is_empty());
}

#[test]
fn drive_without_any_value_uses_thirty_seconds() {
    let _e = clean();
    let config = drive::lookup_config(&KVS::default()).unwrap();
    assert_eq!(config.max_timeout, Duration::from_secs(30));
    // a blank value is trimmed away by the env lookup and counts as unset
    let config = drive::lookup_config(&with(&drive::DEFAULT_KVS, &[("max_timeout", "   ")])).unwrap();
    assert_eq!(config.max_timeout, Duration::from_secs(30));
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
    let mut parsed: HelpKVS = serde_json::from_str(r#"[{"key":"a","type":"string","description":"d","optional":true,"multipleTargets":true}]"#).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!((parsed[0].key.as_str(), parsed[0].optional, parsed[0].multiple_targets), ("a", true, true));
    parsed.push(HelpKV { key: "b".into(), ..Default::default() });
    assert_eq!(parsed.lookup("b").0.key, "b");
    parsed[0].description = "changed".into();
    let json = serde_json::to_value(&parsed).unwrap();
    assert_eq!(json[0]["description"], "changed");
    assert_eq!(json[1]["optional"], false);
    let one: HelpKV = serde_json::from_str(r#"{"key":"k"}"#).unwrap();
    assert!(!one.optional && one.type_.is_empty());
}

#[test]
fn get_kvs_fills_missing_keys_from_the_defaults() {
    let _e = clean();
    let mut config = Config::default();
    config.insert(MULTI.into(), HashMap::from([("t1".to_string(), kvs(&[("endpoint", "http://e")]))]));
    let defaults = HashMap::from([(MULTI.to_string(), kvs(&[("endpoint", "dflt"), ("auth_token", "tok")]))]);
    let sub_system_kvs = config.get_kvs(&format!("{MULTI}:t1"), &defaults).unwrap();
    assert_eq!(sub_system_kvs[0].kvs.get_value("endpoint"), "http://e", "stored values win");
    assert_eq!(sub_system_kvs[0].kvs.get_value("auth_token"), "tok", "missing keys come from the defaults");
    // the whole sub-system: stored targets are completed the same way
    let all = config.get_kvs(MULTI, &defaults).unwrap();
    let t1 = all.iter().find(|sub_system_kvs| sub_system_kvs.sub_system == format!("{MULTI}:t1")).unwrap();
    assert_eq!(t1.kvs.get_value("auth_token"), "tok");
    assert!(all.iter().any(|sub_system_kvs| sub_system_kvs.sub_system == MULTI), "the empty default target is listed with the defaults");
}

#[test]
fn get_kvs_of_an_unconfigured_sub_system_lists_the_defaults() {
    let _e = clean();
    let config = Config::default();
    let sub_system_kvs = config.get_kvs("api", &HashMap::new()).unwrap();
    assert_eq!(sub_system_kvs.len(), 1);
    assert_eq!(sub_system_kvs[0].sub_system, "api");
    assert!(sub_system_kvs[0].kvs.empty(), "nothing configured and no defaults given");
    let defaults = HashMap::from([("api".to_string(), kvs(&[("requests_max", "0")]))]);
    assert_eq!(config.get_kvs("api", &defaults).unwrap()[0].kvs.get_value("requests_max"), "0");
    // a target of a sub-system the config does not have
    assert!(config.get_kvs(&format!("{MULTI}:x"), &defaults).unwrap_err().to_string().contains("doesn't exist"));
    // stored targets of a sub-system that has no defaults are listed as they are
    let mut stored = Config::default();
    stored.insert(MULTI.into(), HashMap::from([("x".to_string(), kvs(&[("endpoint", "e")]))]));
    let listed = stored.get_kvs("notify_web", &HashMap::new()).unwrap();
    assert!(listed.iter().any(|sub_system_kvs| sub_system_kvs.sub_system == format!("{MULTI}:x") && sub_system_kvs.kvs.get_value("endpoint") == "e"));
    // a target when no defaults are registered for the sub-system
    let mut with_target = Config::default();
    with_target.insert(MULTI.into(), HashMap::from([("x".to_string(), kvs(&[("endpoint", "e")]))]));
    assert_eq!(with_target.get_kvs(&format!("{MULTI}:x"), &HashMap::new()).unwrap()[0].kvs.get_value("endpoint"), "e");
}

#[test]
fn methods_on_a_config_without_the_sub_system() {
    let _e = clean();
    let config = Config::default();
    config.check_valid_keys("api", &[]).unwrap();
    assert_eq!(config.get_available_targets(MULTI).unwrap(), vec!["_"]);
    let info = config.get_subsys_info(MULTI, "", false).unwrap();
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
    let test_config = Config::default();
    // identity_ldap is resolvable but this crate registers no defaults for it
    assert_eq!(test_config.resolve_config_param("identity_ldap", "_", "server_addr", false).1, config::VALUE_SOURCE_ABSENT);
    let error = test_config.get_resolved_config_params("identity_ldap", "_", false).unwrap_err().to_string();
    assert!(error.contains("unknown subsystem"), "{error}");
    // a stored sub-system whose target is missing resolves to the default
    let mut test_config = Config::default();
    test_config.insert(SECRETS.into(), HashMap::from([("_".to_string(), kvs(&[("client_id", "x")]))]));
    let (value, source, _) = test_config.resolve_config_param(SECRETS, "other", "client_id", false);
    assert_eq!((value.as_str(), source), ("", config::VALUE_SOURCE_DEF));
}

#[test]
fn resolving_a_secret_that_was_set() {
    let _e = clean();
    let mut test_config = Config::default();
    test_config.insert(SECRETS.into(), HashMap::from([("_".to_string(), kvs(&[("client_secret", "s3cr3t")]))]));
    assert_eq!(test_config.resolve_config_param(SECRETS, "_", "client_secret", false).0, "s3cr3t");
    let (value, source, red) = test_config.resolve_config_param(SECRETS, "_", "client_secret", true);
    assert_eq!((value.as_str(), source, red), ("", config::VALUE_SOURCE_CFG, true));
}

#[test]
fn getting_kvs_with_the_prefix_form() {
    let _e = clean();
    let test_config = config::new();
    let default_kvs = config::DEFAULT_KVS.read().clone();
    // "api" is also a prefix of nothing else, "s" matches several sub-systems
    let sub_system_kvs = test_config.get_kvs("sc", &default_kvs).unwrap();
    assert!(sub_system_kvs.iter().any(|sub_system_kvs| sub_system_kvs.sub_system == "scanner"), "{:?}", sub_system_kvs.iter().map(|sub_system_kvs| &sub_system_kvs.sub_system).collect::<Vec<_>>());
    assert!(sub_system_kvs.iter().all(|sub_system_kvs| sub_system_kvs.sub_system.starts_with("sc")));
}

#[test]
fn go_open_error_texts() {
    use s3lite_config::pkg::quick::go_open_error;
    let denied = go_open_error("/x", std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    assert_eq!(denied.to_string(), "open /x: permission denied");
    assert_eq!(denied.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::PermissionDenied);
    let missing = go_open_error("/y", std::io::Error::from(std::io::ErrorKind::NotFound));
    assert_eq!(missing.to_string(), "open /y: no such file or directory");
    let other = go_open_error("/z", std::io::Error::other("Disk quota exceeded (os error 122)"));
    assert_eq!(other.to_string(), "open /z: disk quota exceeded");
    let empty = go_open_error("/w", std::io::Error::other(""));
    assert_eq!(empty.to_string(), "open /w: ");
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
