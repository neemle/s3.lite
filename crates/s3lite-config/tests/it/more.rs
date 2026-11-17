//! Edge paths of the model that the main suites do not reach: missing sub-systems, overlapping env prefixes, help
//! (de)serialization, parse helpers and small seams.
use crate::common::{clean, env_with, kvs, MULTI, SECRETS};
use s3lite_config::internal::config::{self, api, compress, drive, storageclass as sc, Config, HelpKV, HelpKVS, KVS};
use std::collections::HashMap;
use std::time::Duration;

fn with(base: &KVS, pairs: &[(&str, &str)]) -> KVS {
    let mut k = base.clone();
    for (key, v) in pairs {
        k.Set(key, v);
    }
    k
}

#[test]
fn api_object_max_versions_defaults_to_unlimited_when_unset() {
    let _e = clean();
    let c = api::LookupConfig(&with(&api::DefaultKVS, &[("object_max_versions", "")])).unwrap();
    assert_eq!(c.ObjectMaxVersions, i64::MAX);
}

#[test]
fn compress_empty_lists_keep_the_defaults_out_of_the_config() {
    let _e = clean();
    let c = compress::LookupConfig(&with(&compress::DefaultKVS, &[("enable", "on"), ("extensions", ""), ("mime_types", "")])).unwrap();
    assert!(c.Enabled && c.Extensions.is_empty() && c.MimeTypes.is_empty());
}

#[test]
fn drive_without_any_value_uses_thirty_seconds() {
    let _e = clean();
    let c = drive::LookupConfig(&KVS::default()).unwrap();
    assert_eq!(c.MaxTimeout, Duration::from_secs(30));
    // a blank value is trimmed away by the env lookup and counts as unset
    let c = drive::LookupConfig(&with(&drive::DefaultKVS, &[("max_timeout", "   ")])).unwrap();
    assert_eq!(c.MaxTimeout, Duration::from_secs(30));
}

#[test]
fn storage_class_defaults_without_settings() {
    let _e = clean();
    assert_eq!(sc::Config::default().InlineBlock(), 128 * 1024);
    let one = sc::LookupConfig(&with(&sc::DefaultKVS, &[("rrs", "")]), 1).unwrap();
    assert_eq!((one.Standard.Parity, one.RRS.Parity), (0, 0), "a single drive has no parity at all");
    let eight = sc::LookupConfig(&with(&sc::DefaultKVS, &[("rrs", "")]), 8).unwrap();
    assert_eq!((eight.Standard.Parity, eight.RRS.Parity), (4, 1));
    assert!(sc::validateParity(0, 0, 0).is_ok());
}

#[test]
fn help_kvs_json_and_mutation() {
    let mut h: HelpKVS = serde_json::from_str(r#"[{"key":"a","type":"string","description":"d","optional":true,"multipleTargets":true}]"#).unwrap();
    assert_eq!(h.len(), 1);
    assert_eq!((h[0].Key.as_str(), h[0].Optional, h[0].MultipleTargets), ("a", true, true));
    h.push(HelpKV { Key: "b".into(), ..Default::default() });
    assert_eq!(h.Lookup("b").0.Key, "b");
    h[0].Description = "changed".into();
    let json = serde_json::to_value(&h).unwrap();
    assert_eq!(json[0]["description"], "changed");
    assert_eq!(json[1]["optional"], false);
    let one: HelpKV = serde_json::from_str(r#"{"key":"k"}"#).unwrap();
    assert!(!one.Optional && one.Type.is_empty());
}

#[test]
fn get_kvs_fills_missing_keys_from_the_defaults() {
    let _e = clean();
    let mut c = Config::default();
    c.insert(MULTI.into(), HashMap::from([("t1".to_string(), kvs(&[("endpoint", "http://e")]))]));
    let defaults = HashMap::from([(MULTI.to_string(), kvs(&[("endpoint", "dflt"), ("auth_token", "tok")]))]);
    let t = c.GetKVS(&format!("{MULTI}:t1"), &defaults).unwrap();
    assert_eq!(t[0].KVS.Get("endpoint"), "http://e", "stored values win");
    assert_eq!(t[0].KVS.Get("auth_token"), "tok", "missing keys come from the defaults");
    // the whole sub-system: stored targets are completed the same way
    let all = c.GetKVS(MULTI, &defaults).unwrap();
    let t1 = all.iter().find(|t| t.SubSystem == format!("{MULTI}:t1")).unwrap();
    assert_eq!(t1.KVS.Get("auth_token"), "tok");
    assert!(all.iter().any(|t| t.SubSystem == MULTI), "the empty default target is listed with the defaults");
}

#[test]
fn get_kvs_of_an_unconfigured_sub_system_lists_the_defaults() {
    let _e = clean();
    let c = Config::default();
    let t = c.GetKVS("api", &HashMap::new()).unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].SubSystem, "api");
    assert!(t[0].KVS.Empty(), "nothing configured and no defaults given");
    let defaults = HashMap::from([("api".to_string(), kvs(&[("requests_max", "0")]))]);
    assert_eq!(c.GetKVS("api", &defaults).unwrap()[0].KVS.Get("requests_max"), "0");
    // a target of a sub-system the config does not have
    assert!(c.GetKVS(&format!("{MULTI}:x"), &defaults).unwrap_err().to_string().contains("doesn't exist"));
    // stored targets of a sub-system that has no defaults are listed as they are
    let mut stored = Config::default();
    stored.insert(MULTI.into(), HashMap::from([("x".to_string(), kvs(&[("endpoint", "e")]))]));
    let listed = stored.GetKVS("notify_web", &HashMap::new()).unwrap();
    assert!(listed.iter().any(|t| t.SubSystem == format!("{MULTI}:x") && t.KVS.Get("endpoint") == "e"));
    // a target when no defaults are registered for the sub-system
    let mut with_target = Config::default();
    with_target.insert(MULTI.into(), HashMap::from([("x".to_string(), kvs(&[("endpoint", "e")]))]));
    assert_eq!(with_target.GetKVS(&format!("{MULTI}:x"), &HashMap::new()).unwrap()[0].KVS.Get("endpoint"), "e");
}

#[test]
fn methods_on_a_config_without_the_sub_system() {
    let _e = clean();
    let c = Config::default();
    c.CheckValidKeys("api", &[]).unwrap();
    assert_eq!(c.GetAvailableTargets(MULTI).unwrap(), vec!["_"]);
    let info = c.GetSubsysInfo(MULTI, "", false).unwrap();
    assert_eq!(info.len(), 1);
    assert!(info[0].Config.Empty(), "no stored values for a sub-system the config lacks");
}

#[test]
fn env_targets_with_overlapping_prefixes_pick_the_longest_one() {
    let _e = env_with(&[
        ("S3LITE_NOTIFY_WEBHOOK_TOK_EXT_t1", "x"),
        ("S3LITE_NOTIFY_WEBHOOK_ZZ_LONG_t2", "y"),
        ("S3LITE_NOTIFY_WEBHOOK_ENDPOINT_", "empty target names are ignored"),
    ]);
    let targets = Config::default().GetAvailableTargets(MULTI).unwrap();
    assert_eq!(targets, vec!["_", "t1", "t2"]);
}

#[test]
fn resolving_for_sub_systems_without_registered_defaults() {
    let _e = clean();
    let c = Config::default();
    // identity_ldap is resolvable but this crate registers no defaults for it
    assert_eq!(c.ResolveConfigParam("identity_ldap", "_", "server_addr", false).1, config::ValueSourceAbsent);
    let err = c.GetResolvedConfigParams("identity_ldap", "_", false).unwrap_err().to_string();
    assert!(err.contains("unknown subsystem"), "{err}");
    // a stored sub-system whose target is missing resolves to the default
    let mut c = Config::default();
    c.insert(SECRETS.into(), HashMap::from([("_".to_string(), kvs(&[("client_id", "x")]))]));
    let (v, src, _) = c.ResolveConfigParam(SECRETS, "other", "client_id", false);
    assert_eq!((v.as_str(), src), ("", config::ValueSourceDef));
}

#[test]
fn resolving_a_secret_that_was_set() {
    let _e = clean();
    let mut c = Config::default();
    c.insert(SECRETS.into(), HashMap::from([("_".to_string(), kvs(&[("client_secret", "s3cr3t")]))]));
    assert_eq!(c.ResolveConfigParam(SECRETS, "_", "client_secret", false).0, "s3cr3t");
    let (v, src, red) = c.ResolveConfigParam(SECRETS, "_", "client_secret", true);
    assert_eq!((v.as_str(), src, red), ("", config::ValueSourceCfg, true));
}

#[test]
fn getting_kvs_with_the_prefix_form() {
    let _e = clean();
    let c = config::New();
    let d = config::DefaultKVS.read().clone();
    // "api" is also a prefix of nothing else, "s" matches several sub-systems
    let t = c.GetKVS("sc", &d).unwrap();
    assert!(t.iter().any(|t| t.SubSystem == "scanner"), "{:?}", t.iter().map(|t| &t.SubSystem).collect::<Vec<_>>());
    assert!(t.iter().all(|t| t.SubSystem.starts_with("sc")));
}

#[test]
fn go_open_error_texts() {
    use s3lite_config::pkg::quick::GoOpenError;
    let denied = GoOpenError("/x", std::io::Error::from(std::io::ErrorKind::PermissionDenied));
    assert_eq!(denied.to_string(), "open /x: permission denied");
    assert_eq!(denied.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::PermissionDenied);
    let missing = GoOpenError("/y", std::io::Error::from(std::io::ErrorKind::NotFound));
    assert_eq!(missing.to_string(), "open /y: no such file or directory");
    let other = GoOpenError("/z", std::io::Error::other("Disk quota exceeded (os error 122)"));
    assert_eq!(other.to_string(), "open /z: disk quota exceeded");
    let empty = GoOpenError("/w", std::io::Error::other(""));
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
    let merged = loaded.Merge();
    for removed in ["lambda_webhook", "subnet", "callhome"] {
        assert!(!merged.contains_key(removed), "{removed} is no sub-system of this release");
    }
    assert_eq!(merged.kv("api", "_").Get("requests_max"), "77");
    assert!(merged.contains_key("notify_webhook") && merged.contains_key("scanner"), "the missing sub-systems get their defaults");
}
