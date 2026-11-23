use crate::common::{MULTI, SECRETS, clean, env_with, kvs};
use s3lite_config::internal::config;
use s3lite_config::internal::config::{Config, KVS, ValueSource};
use std::collections::HashMap;
use crate::setkvs::kvs_keys::defaults;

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
