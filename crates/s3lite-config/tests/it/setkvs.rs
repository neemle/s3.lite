//! SetKVS / GetKVS / DelKVS / Merge / Clone / CheckValidKeys and the target and env resolution on `Config`.
use crate::common::{clean, env_with, kvs, MULTI, SECRETS};
use s3lite_config::internal::config::{self, Config, ValueSource, KVS};
use std::collections::HashMap;

fn defaults() -> HashMap<String, KVS> {
    config::DEFAULT_KVS.read().clone()
}

fn set(cfg: &mut Config, line: &str) -> anyhow::Result<bool> {
    cfg.set_kvs(line, &defaults())
}

#[test]
fn set_kvs_parses_quoted_and_multi_word_values() {
    let _e = clean();
    let mut cfg = config::new();
    assert!(set(&mut cfg, "api requests_max=10 cors_allow_origin=\"http://a http://b\"").unwrap());
    assert_eq!(cfg.kv("api", "_").get_value("requests_max"), "10");
    assert_eq!(cfg.kv("api", "_").get_value("cors_allow_origin"), "http://a http://b");
    // the untouched keys keep their defaults
    assert_eq!(cfg.kv("api", "_").get_value("cluster_deadline"), "10s");
    // quotes around single words are stripped
    set(&mut cfg, "api list_quorum='optimal'").unwrap();
    assert_eq!(cfg.kv("api", "_").get_value("list_quorum"), "optimal");
}

#[test]
fn set_kvs_fills_the_defaults_a_stored_target_lacks() {
    let _e = clean();
    let mut cfg = config::new();
    cfg.insert("api".to_string(), HashMap::from([("_".to_string(), kvs(&[("requests_max", "7")]))]));
    set(&mut cfg, "api cluster_deadline=3s").unwrap();
    let stored = cfg.kv("api", "_");
    assert_eq!((stored.get_value("requests_max"), stored.get_value("cluster_deadline")), ("7".to_string(), "3s".to_string()));
    assert_eq!(stored.get_value("list_quorum"), "strict", "a key the stored target lacked comes from the defaults");
}

#[test]
fn a_kvs_is_a_list_or_null_in_json() {
    assert!(serde_json::from_str::<KVS>("null").unwrap().is_empty(), "Go writes a nil list as null");
    assert_eq!(serde_json::from_str::<KVS>(r#"[{"key":"a","value":"1"}]"#).unwrap().get_value("a"), "1");
    assert!(serde_json::from_str::<KVS>("5").is_err());
}

#[test]
fn set_kvs_returns_false_for_static_sub_systems() {
    let _e = clean();
    let mut cfg = config::new();
    assert!(!set(&mut cfg, "site name=rack1 region=us-east-1").unwrap());
}

#[test]
fn set_kvs_rejects_bad_input() {
    let _e = clean();
    let mut cfg = config::new();
    let cases = [
        ("", "input arguments cannot be empty"),
        ("nosuch a=b", "unknown sub-system"),
        ("api", "must have key"),
        ("api   ", "cannot have empty keys"),
        ("api nokeyshere", "cannot have empty keys"),
        ("api:t2 requests_max=1", "only supports single target"),
    ];
    for (line, want) in cases {
        let error = set(&mut cfg, line).unwrap_err().to_string();
        assert!(error.contains(want), "{line:?}: {error}");
    }
}

#[test]
fn set_kvs_implicit_enable_for_sub_systems_that_have_it() {
    let _e = clean();
    let mut cfg = config::new();
    set(&mut cfg, "compression extensions=.log").unwrap();
    assert_eq!(cfg.kv("compression", "_").get_value("enable"), "on", "enable defaults to on when a key is set");
    set(&mut cfg, "compression enable=off").unwrap();
    assert_eq!(cfg.kv("compression", "_").get_value("enable"), "off");
    assert_eq!(cfg.kv("compression", "_").get_value("extensions"), ".log", "earlier values survive");
}

#[test]
fn set_kvs_comment_is_kept_and_checked_last() {
    let _e = clean();
    let mut cfg = config::new();
    set(&mut cfg, "api comment=\"my note\" requests_max=3").unwrap();
    assert_eq!(cfg.kv("api", "_").get_value("comment"), "my note");
    assert_eq!(cfg.kv("api", "_").get_value("requests_max"), "3");
}

#[test]
fn set_kvs_requires_non_optional_keys_when_enabled() {
    let _e = clean();
    let mut cfg = config::new();
    let error = set(&mut cfg, &format!("{MULTI} enable=on")).unwrap_err().to_string();
    assert!(error.contains("'endpoint' is not optional"), "{error}");
    // switched off, the key may stay empty
    set(&mut cfg, &format!("{MULTI}:one enable=off")).unwrap();
    set(&mut cfg, &format!("{MULTI}:two endpoint=http://h enable=on")).unwrap();
    assert_eq!(cfg.kv(MULTI, "two").get_value("endpoint"), "http://h");
}

#[test]
fn set_kvs_folds_continuation_tokens_into_the_previous_value() {
    let _e = clean();
    let mut cfg = config::new();
    set(&mut cfg, &format!("{MULTI}:x enable=off endpoint=a b c")).unwrap();
    assert_eq!(cfg.kv(MULTI, "x").get_value("endpoint"), "a b c");
}

#[test]
fn del_kvs_resets_keys_and_removes_targets() {
    let _e = clean();
    let mut cfg = config::new();
    set(&mut cfg, &format!("{MULTI}:one endpoint=http://one auth_token=tok")).unwrap();
    cfg.del_kvs(&format!("{MULTI}:one auth_token")).unwrap();
    assert_eq!(cfg.kv(MULTI, "one").get_value("auth_token"), "", "keys with a default are reset to it");
    assert_eq!(cfg.kv(MULTI, "one").get_value("endpoint"), "http://one");
    cfg.del_kvs(&format!("{MULTI}:one")).unwrap();
    assert!(cfg.sub(MULTI).get("one").is_none());
}

#[test]
fn del_kvs_failures_and_unknown_sub_systems() {
    let _e = clean();
    let mut cfg = config::new();
    let error = cfg.del_kvs(&format!("{MULTI}:ghost")).unwrap_err();
    assert!(error.downcast_ref::<config::ErrConfigNotFound>().is_some(), "{error}");
    assert!(error.to_string().contains("already deleted or does not exist"));
    set(&mut cfg, &format!("{MULTI}:one endpoint=http://one")).unwrap();
    let error = cfg.del_kvs(&format!("{MULTI}:one nosuchkey")).unwrap_err();
    assert!(error.downcast_ref::<config::ErrConfigNotFound>().is_some());
    // an unknown sub-system is removed without complaint when named alone
    cfg.insert("legacy_thing".into(), HashMap::new());
    cfg.del_kvs("legacy_thing").unwrap();
    assert!(!cfg.contains_key("legacy_thing"));
    // but it is an error with arguments
    assert!(cfg.del_kvs("legacy_thing x").is_err());
    assert!(cfg.del_kvs("").is_err());
    // a key without a default is deleted
    let mut extra = config::new();
    extra.get_mut(MULTI).unwrap().insert("o".into(), kvs(&[("endpoint", "e"), ("zzz", "1")]));
    extra.del_kvs(&format!("{MULTI}:o zzz")).unwrap();
    assert!(!extra.kv(MULTI, "o").lookup("zzz").1);
}

#[test]
fn config_merge_fills_defaults_and_removes_deleted_keys() {
    let _e = clean();
    let mut cfg = Config::default();
    cfg.insert("api".into(), HashMap::from([("_".to_string(), kvs(&[("requests_max", "9"), ("replication_workers", "3")]))]));
    // crawler is a known sub-system again (it is part of the list), so it is kept as is
    cfg.insert("crawler".into(), HashMap::from([("_".to_string(), kvs(&[("delay", "5")]))]));
    // a sub-system that no longer exists is dropped
    cfg.insert("gone".into(), HashMap::from([("_".to_string(), kvs(&[("x", "1")]))]));
    let merged = cfg.merge();
    assert_eq!(merged.kv("api", "_").get_value("requests_max"), "9");
    assert_eq!(merged.kv("api", "_").get_value("cluster_deadline"), "10s", "defaults are added");
    assert!(!merged.kv("api", "_").lookup("replication_workers").1, "deleted keys are removed");
    assert_eq!(merged.kv("crawler", "_").get_value("delay"), "5");
    assert!(!merged.contains_key("gone"));
    assert_eq!(config::RENAMED_SUBSYS["crawler"], "scanner");
    assert_eq!(config::DELETED_SUB_SYS_KEYS["api"], vec!["replication_workers", "replication_failed_workers"]);
}

#[test]
fn config_merge_with_moves_renamed_sub_systems() {
    let _e = clean();
    let mut cfg = Config::default();
    cfg.insert("oldscanner".into(), HashMap::from([("_".to_string(), kvs(&[("delay", "5")]))]));
    cfg.insert("gone".into(), HashMap::from([("_".to_string(), kvs(&[("x", "1")]))]));
    let renames = HashMap::from([("oldscanner".to_string(), "scanner".to_string())]);
    let deleted = HashMap::from([("scanner".to_string(), vec!["idle_speed".to_string()])]);
    let merged = cfg.merge_with(&renames, &deleted);
    assert_eq!(merged.kv("scanner", "_").get_value("delay"), "5", "the stored value of the old name wins");
    assert_eq!(merged.kv("scanner", "_").get_value("speed"), "default", "the defaults of the new name are added");
    assert!(!merged.kv("scanner", "_").lookup("idle_speed").1, "keys deleted from the new sub-system are removed");
    assert!(!merged.contains_key("gone") && !merged.contains_key("oldscanner"));
}

#[test]
fn config_clone_is_deep() {
    let _e = clean();
    let mut cfg = config::new();
    set(&mut cfg, "api requests_max=2").unwrap();
    let mut copy = cfg.duplicate();
    assert_eq!(copy.kv("api", "_").get_value("requests_max"), "2");
    copy.get_mut("api").unwrap().get_mut("_").unwrap().set("requests_max", "99");
    assert_eq!(cfg.kv("api", "_").get_value("requests_max"), "2");
}

#[test]
fn new_config_has_every_sub_system_with_its_defaults() {
    let _e = clean();
    let cfg = config::new();
    for name in config::SUB_SYSTEMS.to_slice() {
        assert!(cfg.sub(&name).contains_key("_"), "{name}");
    }
    assert_eq!(cfg.kv("api", "_").get_value("requests_max"), "0");
    assert_eq!(cfg.kv("heal", "_").get_value("bitrotscan"), "off");
}

#[test]
fn check_valid_keys_function() {
    let ok = kvs(&[("a", "1"), ("comment", "c"), ("old", "x")]);
    let valid = kvs(&[("a", "")]);
    config::check_valid_keys("api", &ok, &valid, &["old"]).unwrap();
    let bad = kvs(&[("a", "1"), ("zzz", "secret")]);
    let error = config::check_valid_keys("api", &bad, &valid, &[]).unwrap_err().to_string();
    assert!(error.contains("invalid keys (zzz) for 'api'"), "{error}");
    assert!(!error.contains("secret"), "values never appear in the error");
}

#[test]
fn check_valid_keys_method_validates_stored_keys_and_env() {
    let _e = clean();
    let mut cfg = config::new();
    cfg.check_valid_keys("api", &[]).unwrap();
    cfg.get_mut("api").unwrap().get_mut("_").unwrap().set("bogus", "v");
    let error = cfg.check_valid_keys("api", &[]).unwrap_err().to_string();
    assert!(error.contains("found invalid keys (bogus) for 'api:_'"), "{error}");
    cfg.check_valid_keys("api", &["bogus".to_string()]).unwrap_err(); // deprecated list only excludes valid keys
    let error = cfg.check_valid_keys("nosuch", &[]).unwrap_err().to_string();
    assert!(error.contains("Subsystem nosuch does not exist"));
}

#[test]
fn check_valid_keys_method_rejects_unknown_env_vars() {
    let _e = env_with(&[("S3LITE_API_NOT_A_KEY", "1")]);
    let cfg = config::new();
    let error = cfg.check_valid_keys("api", &[]).unwrap_err().to_string();
    assert!(error.contains("environment variables are unknown: S3LITE_API_NOT_A_KEY"), "{error}");
    drop(_e);
    // multi-target: S3LITE_NOTIFY_WEBHOOK_ENDPOINT_<target> is valid, a stray suffix on an unknown key is not
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_ENDPOINT_primary", "http://x"), ("S3LITE_NOTIFY_WEBHOOK_ENDPOINT", "http://d")]);
    config::new().check_valid_keys(MULTI, &[]).unwrap();
    drop(_e);
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_BOGUS_primary", "x")]);
    assert!(config::new().check_valid_keys(MULTI, &[]).is_err());
}

#[test]
fn env_var_names() {
    assert_eq!(config::get_env_var_name("api", "_", "requests_max"), "S3LITE_API_REQUESTS_MAX");
    assert_eq!(config::get_env_var_name("notify_webhook", "one", "endpoint"), "S3LITE_NOTIFY_WEBHOOK_ENDPOINT_one");
}

#[test]
fn available_targets_merge_store_and_env() {
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_ENDPOINT_envone", "http://e"), ("S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN_envtwo", "t")]);
    let mut cfg = config::new();
    cfg.get_mut(MULTI).unwrap().insert("stored".into(), kvs(&[("endpoint", "http://s")]));
    let targets = cfg.get_available_targets(MULTI).unwrap();
    assert_eq!(targets, vec!["_", "envone", "envtwo", "stored"]);
    assert_eq!(cfg.get_available_targets("api").unwrap(), vec!["_"], "single-target sub-systems have only the default");
    let error = cfg.get_available_targets("nosuch").unwrap_err().to_string();
    assert!(error.contains("Subsystem nosuch does not exist"));
}

#[test]
fn targets_named_in_either_spelling_are_found_once() {
    let _e = env_with(&[
        ("MINIO_NOTIFY_WEBHOOK_ENDPOINT_legacy", "http://l"),
        ("S3LITE_NOTIFY_WEBHOOK_ENDPOINT_both", "http://p"),
        ("MINIO_NOTIFY_WEBHOOK_ENDPOINT_both", "http://l"),
    ]);
    let targets = config::new().get_available_targets(MULTI).unwrap();
    assert_eq!(targets, vec!["_", "both", "legacy"], "dynamic target names work with both prefixes, once each");
}

#[test]
fn resolve_config_param_precedence() {
    let _e = clean();
    let mut cfg = Config::default();
    // unsupported sub-system and unknown key
    assert_eq!(cfg.resolve_config_param("api", "_", "requests_max", false).1, config::VALUE_SOURCE_ABSENT);
    assert_eq!(cfg.resolve_config_param(SECRETS, "_", "nosuchkey", false).1, config::VALUE_SOURCE_ABSENT);
    // default, then stored, then env
    let (value, source, red) = cfg.resolve_config_param(SECRETS, "", "client_id", false);
    assert_eq!((value.as_str(), source, red), ("", config::VALUE_SOURCE_DEF, false));
    cfg.insert(SECRETS.to_string(), HashMap::from([("_".to_string(), kvs(&[("client_id", "from-store")]))]));
    assert_eq!(cfg.resolve_config_param(SECRETS, "_", "client_id", false), ("from-store".to_string(), config::VALUE_SOURCE_CFG, false));
    drop(_e);
    let _e = env_with(&[("S3LITE_IDENTITY_OPENID_CLIENT_ID", "from-env")]);
    assert_eq!(cfg.resolve_config_param(SECRETS, "_", "client_id", false), ("from-env".to_string(), config::VALUE_SOURCE_ENV, false));
    // the comment key is always resolvable
    assert_eq!(cfg.resolve_config_param(SECRETS, "_", "comment", false).1, config::VALUE_SOURCE_DEF);
    // a secret is redacted on request, whatever its source
    let (value, source, red) = cfg.resolve_config_param(SECRETS, "_", "client_secret", true);
    assert_eq!((value.as_str(), source, red), ("", config::VALUE_SOURCE_DEF, true));
}

#[test]
fn resolved_params_list_sources_and_skip_redacted_secrets() {
    let _e = clean();
    let mut cfg = config::new();
    let error = cfg.get_resolved_config_params("api", "_", false).unwrap_err().to_string();
    assert!(error.contains("unsupported subsystem"));
    cfg.get_mut(SECRETS).unwrap().get_mut("_").unwrap().set("client_id", "cid");
    cfg.get_mut(SECRETS).unwrap().get_mut("_").unwrap().set("comment", "hello");
    let resolved = cfg.get_resolved_config_params(SECRETS, "_", true).unwrap();
    let keys: Vec<_> = resolved.iter().map(|k| k.key.as_str()).collect();
    assert_eq!(keys, vec!["enable", "client_id", "comment"], "the secret is skipped, the comment appended");
    assert_eq!(resolved[1].value, "cid");
    assert_eq!(resolved[1].src, config::VALUE_SOURCE_CFG);
    assert_eq!(resolved[0].src, ValueSource(1), "values equal to the default report the default source");
    let all = cfg.get_resolved_config_params(SECRETS, "_", false).unwrap();
    assert!(all.iter().any(|k| k.key == "client_secret"));
}

#[test]
fn subsys_info_reports_config_defaults_and_env() {
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_ENDPOINT", "http://env"), ("S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN", "tok")]);
    let mut cfg = config::new();
    cfg.get_mut(MULTI).unwrap().insert("t1".into(), kvs(&[("endpoint", "http://t1"), ("auth_token", "sec")]));
    let all = cfg.get_subsys_info(MULTI, "", false).unwrap();
    assert_eq!(all.len(), 2);
    let t1 = all.iter().find(|i| i.target == "t1").unwrap();
    assert_eq!(t1.config.get_value("auth_token"), "sec");
    assert!(t1.defaults.lookup("comment").1, "the comment key is added to the defaults");
    let def = all.iter().find(|i| i.target == "_").unwrap();
    assert_eq!(def.env_map["endpoint"].value, "http://env");
    assert_eq!(def.env_map["endpoint"].name, "S3LITE_NOTIFY_WEBHOOK_ENDPOINT");
    // redaction hides the secret in the store and in the env map
    let red = cfg.get_subsys_info(MULTI, "t1", true).unwrap();
    assert_eq!(red.len(), 1);
    assert!(!red[0].config.lookup("auth_token").1);
    let red_def = cfg.get_subsys_info(MULTI, "_", true).unwrap();
    assert!(!red_def[0].env_map.contains_key("auth_token"));
    assert!(red_def[0].env_map.contains_key("endpoint"));
    let error = cfg.get_subsys_info(MULTI, "nope", false).unwrap_err().to_string();
    assert!(error.contains("there is no target `nope`"), "{error}");
    assert!(cfg.get_subsys_info("nosuch", "", false).is_err());
}

#[test]
fn subsys_info_writes_the_config_text() {
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_ENDPOINT", "http://env")]);
    let mut cfg = config::new();
    cfg.get_mut(MULTI).unwrap().insert("t1".into(), kvs(&[("enable", "on"), ("endpoint", "http://t1"), ("unknown", "x")]));
    let info = cfg.get_subsys_info(MULTI, "t1", false).unwrap();
    let mut out = String::new();
    info[0].write_to(&mut out, false);
    assert_eq!(out, "notify_webhook:t1 endpoint=http://t1 \n", "enable=on is implied, unknown keys are dropped");
    let mut off = String::new();
    info[0].write_to(&mut off, true);
    assert!(off.starts_with("# notify_webhook:t1 "), "{off}");
    let def = cfg.get_subsys_info(MULTI, "_", false).unwrap();
    let mut with_env = String::new();
    def[0].write_to(&mut with_env, false);
    assert!(with_env.starts_with("# S3LITE_NOTIFY_WEBHOOK_ENDPOINT=http://env\nnotify_webhook "), "{with_env}");
    let mut envs = String::new();
    def[0].add_env_string(&mut envs);
    assert_eq!(envs, "# S3LITE_NOTIFY_WEBHOOK_ENDPOINT=http://env\n");
}

#[test]
fn hidden_empty_keys_are_not_written() {
    let _e = clean();
    let mut cfg = config::new();
    let defaults = kvs(&[("endpoint", "")]);
    let info = config::SubsysInfo {
        sub_sys: "api".into(),
        target: "_".into(),
        defaults: config::KVS(vec![config::KV { key: "hidden".into(), value: String::new(), hidden_if_empty: true }, defaults.0[0].clone()]),
        config: kvs(&[("hidden", ""), ("endpoint", "")]),
        env_map: HashMap::new(),
    };
    let mut out = String::new();
    info.write_to(&mut out, false);
    assert_eq!(out, "api endpoint= \n");
    cfg.clear();
    assert!(cfg.is_empty());
}

#[test]
fn redact_sensitive_info_masks_sensitive_values_only() {
    let _e = clean();
    let mut cfg = config::new();
    cfg.get_mut(MULTI).unwrap().insert("t1".into(), kvs(&[("endpoint", "http://secret-host"), ("auth_token", "")]));
    cfg.get_mut(SECRETS).unwrap().insert("_".into(), kvs(&[("client_id", "visible"), ("client_secret", "hidden")]));
    let red = cfg.redact_sensitive_info();
    assert_eq!(red.kv(MULTI, "t1").get_value("endpoint"), "*redacted*");
    assert_eq!(red.kv(MULTI, "t1").get_value("auth_token"), "", "empty values are left alone");
    assert_eq!(red.kv(SECRETS, "_").get_value("client_id"), "visible");
    assert_eq!(red.kv(SECRETS, "_").get_value("client_secret"), "*redacted*");
    assert_eq!(cfg.kv(SECRETS, "_").get_value("client_secret"), "hidden", "the original is untouched");
}

#[test]
fn value_source_constants_are_ordered() {
    assert_eq!(config::VALUE_SOURCE_ABSENT, ValueSource(0));
    assert_eq!(config::VALUE_SOURCE_DEF, ValueSource(1));
    assert_eq!(config::VALUE_SOURCE_CFG, ValueSource(2));
    assert_eq!(config::VALUE_SOURCE_ENV, ValueSource(3));
    assert_eq!(ValueSource::default(), config::VALUE_SOURCE_ABSENT);
}
