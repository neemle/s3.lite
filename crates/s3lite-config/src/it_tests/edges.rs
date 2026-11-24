//! The other side of conditions that the contract tests cross only one way: short-circuited checks, key shapes that
//! look almost valid, and settings that are present in one half of a pair only.
use crate::it_tests::common::{clean, env_with, kvs, MULTI, SECRETS};
use crate::internal::config::{self, storageclass as sc};
use std::collections::HashMap;

#[test]
fn reading_a_dynamic_line_after_a_static_one_keeps_the_config_static() {
    let _e = clean();
    let mut cfg = config::new();
    assert!(!cfg.read_config(&mut "site name=abc\napi requests_max=2\n".as_bytes()).unwrap());
    assert_eq!(cfg.kv("api", "_").get_value("requests_max"), "2", "the later line is still applied");
}

#[test]
fn deleting_from_an_unknown_or_single_target_sub_system_fails() {
    let _e = clean();
    let mut cfg = config::new();
    // an unknown sub-system with keys cannot be removed as a whole
    let error = cfg.del_kvs("nosuch key=value").unwrap_err().to_string();
    assert!(error.contains("unknown sub-system"), "{error}");
    // a known single target sub-system has no named targets
    let error = cfg.del_kvs("site:other").unwrap_err().to_string();
    assert!(error.contains("only supports single target"), "{error}");
}

#[test]
fn environment_variables_that_only_look_like_a_target_are_unknown() {
    // shorter than any `<prefix><target>`, and long enough but with another parameter name
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_X", "1"), ("S3LITE_NOTIFY_WEBHOOK_NOSUCHPARAMETER_T1", "1")]);
    let cfg = config::new();
    let error = cfg.check_valid_keys(MULTI, &[]).unwrap_err().to_string();
    assert!(error.contains("S3LITE_NOTIFY_WEBHOOK_X") && error.contains("S3LITE_NOTIFY_WEBHOOK_NOSUCHPARAMETER_T1"), "{error}");
}

#[test]
fn a_comment_from_the_environment_is_a_resolved_parameter() {
    let _e = env_with(&[("S3LITE_IDENTITY_OPENID_COMMENT", "from the environment")]);
    let cfg = config::new();
    let rows = cfg.get_resolved_config_params(SECRETS, "_", false).unwrap();
    let comment = rows.iter().find(|row| row.key == "comment").expect("a comment from the environment is listed");
    assert_eq!((comment.value.as_str(), comment.src), ("from the environment", config::VALUE_SOURCE_ENV));
    drop(_e);
    let _e = clean();
    let rows = cfg.get_resolved_config_params(SECRETS, "_", false).unwrap();
    assert!(rows.iter().all(|row| row.key != "comment"), "an unset comment is not listed");
}

#[test]
fn hidden_keys_with_a_value_are_written() {
    let _e = clean();
    let info = config::SubsysInfo {
        sub_sys: "api".into(),
        target: "_".into(),
        defaults: config::KVS(vec![config::KV { key: "hidden".into(), value: String::new(), hidden_if_empty: true }]),
        config: kvs(&[("hidden", "set")]),
        env_map: HashMap::new(),
    };
    let mut out = String::new();
    info.write_to(&mut out, false);
    assert_eq!(out, "api hidden=set \n");
}

#[test]
fn legacy_storage_class_migration_needs_only_one_of_the_two_classes() {
    let mut only_rrs = sc::Config::default();
    only_rrs.rrs = sc::StorageClass { parity: 1 };
    let mut migrated = config::Config::default();
    sc::set_storage_class(&mut migrated, &only_rrs);
    assert_eq!(migrated.kv("storage_class", "_").get_value("rrs"), "EC:1");
    assert_eq!(migrated.kv("storage_class", "_").get_value("standard"), "");
}
