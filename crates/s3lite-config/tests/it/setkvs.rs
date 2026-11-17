//! SetKVS / GetKVS / DelKVS / Merge / Clone / CheckValidKeys and the target and env resolution on `Config`.
use crate::common::{clean, env_with, kvs, MULTI, SECRETS};
use s3lite_config::internal::config::{self, Config, ValueSource, KVS};
use std::collections::HashMap;

fn defaults() -> HashMap<String, KVS> {
    config::DefaultKVS.read().clone()
}

fn set(c: &mut Config, line: &str) -> anyhow::Result<bool> {
    c.SetKVS(line, &defaults())
}

#[test]
fn set_kvs_parses_quoted_and_multi_word_values() {
    let _e = clean();
    let mut c = config::New();
    assert!(set(&mut c, "api requests_max=10 cors_allow_origin=\"http://a http://b\"").unwrap());
    assert_eq!(c.kv("api", "_").Get("requests_max"), "10");
    assert_eq!(c.kv("api", "_").Get("cors_allow_origin"), "http://a http://b");
    // the untouched keys keep their defaults
    assert_eq!(c.kv("api", "_").Get("cluster_deadline"), "10s");
    // quotes around single words are stripped
    set(&mut c, "api list_quorum='optimal'").unwrap();
    assert_eq!(c.kv("api", "_").Get("list_quorum"), "optimal");
}

#[test]
fn set_kvs_returns_false_for_static_sub_systems() {
    let _e = clean();
    let mut c = config::New();
    assert!(!set(&mut c, "site name=rack1 region=us-east-1").unwrap());
}

#[test]
fn set_kvs_rejects_bad_input() {
    let _e = clean();
    let mut c = config::New();
    let cases = [
        ("", "input arguments cannot be empty"),
        ("nosuch a=b", "unknown sub-system"),
        ("api", "must have key"),
        ("api   ", "cannot have empty keys"),
        ("api nokeyshere", "cannot have empty keys"),
        ("api:t2 requests_max=1", "only supports single target"),
    ];
    for (line, want) in cases {
        let err = set(&mut c, line).unwrap_err().to_string();
        assert!(err.contains(want), "{line:?}: {err}");
    }
}

#[test]
fn set_kvs_implicit_enable_for_sub_systems_that_have_it() {
    let _e = clean();
    let mut c = config::New();
    set(&mut c, "compression extensions=.log").unwrap();
    assert_eq!(c.kv("compression", "_").Get("enable"), "on", "enable defaults to on when a key is set");
    set(&mut c, "compression enable=off").unwrap();
    assert_eq!(c.kv("compression", "_").Get("enable"), "off");
    assert_eq!(c.kv("compression", "_").Get("extensions"), ".log", "earlier values survive");
}

#[test]
fn set_kvs_comment_is_kept_and_checked_last() {
    let _e = clean();
    let mut c = config::New();
    set(&mut c, "api comment=\"my note\" requests_max=3").unwrap();
    assert_eq!(c.kv("api", "_").Get("comment"), "my note");
    assert_eq!(c.kv("api", "_").Get("requests_max"), "3");
}

#[test]
fn set_kvs_requires_non_optional_keys_when_enabled() {
    let _e = clean();
    let mut c = config::New();
    let err = set(&mut c, &format!("{MULTI} enable=on")).unwrap_err().to_string();
    assert!(err.contains("'endpoint' is not optional"), "{err}");
    // switched off, the key may stay empty
    set(&mut c, &format!("{MULTI}:one enable=off")).unwrap();
    set(&mut c, &format!("{MULTI}:two endpoint=http://h enable=on")).unwrap();
    assert_eq!(c.kv(MULTI, "two").Get("endpoint"), "http://h");
}

#[test]
fn set_kvs_folds_continuation_tokens_into_the_previous_value() {
    let _e = clean();
    let mut c = config::New();
    set(&mut c, &format!("{MULTI}:x enable=off endpoint=a b c")).unwrap();
    assert_eq!(c.kv(MULTI, "x").Get("endpoint"), "a b c");
}

#[test]
fn get_kvs_by_target_and_by_prefix() {
    let _e = clean();
    let mut c = config::New();
    set(&mut c, &format!("{MULTI}:one endpoint=http://one")).unwrap();
    let d = defaults();
    let t = c.GetKVS(&format!("{MULTI}:one"), &d).unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].SubSystem, format!("{MULTI}:one"));
    assert_eq!(t[0].KVS.Get("endpoint"), "http://one");
    assert_eq!(t[0].KVS.Get("auth_token"), "", "missing keys are filled from the defaults");

    let all = c.GetKVS("notify_web", &d).unwrap();
    let names: Vec<_> = all.iter().map(|t| t.SubSystem.clone()).collect();
    assert!(names.contains(&format!("{MULTI}:one")), "{names:?}");
    assert!(names.contains(&MULTI.to_string()), "the default target is listed: {names:?}");
}

#[test]
fn get_kvs_rejects_bad_selectors() {
    let _e = clean();
    let c = config::New();
    let d = defaults();
    let cases = [
        ("", "input cannot be empty"),
        ("api compression", "invalid number of arguments"),
        ("nosuch", "unknown sub-system"),
        (&format!("{MULTI}:"), "cannot be empty"),
        (&format!("{MULTI}:ghost"), "doesn't exist"),
        ("nosuch:x", "unknown sub-system"),
    ];
    for (sel, want) in cases {
        let err = c.GetKVS(sel, &d).unwrap_err().to_string();
        assert!(err.contains(want), "{sel:?}: {err}");
    }
}

#[test]
fn get_kvs_of_a_whole_sub_system_lists_defaults_and_overrides() {
    let _e = clean();
    let mut c = config::New();
    c.get_mut("api").unwrap().insert("_".into(), KVS::default());
    set(&mut c, "api requests_max=4").unwrap();
    let d = defaults();
    let t = c.GetKVS("api", &d).unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].KVS.Get("requests_max"), "4");
    assert_eq!(t[0].KVS.Get("cluster_deadline"), "10s");
    // an empty default target is reported with the defaults of the sub-system
    c.get_mut("api").unwrap().insert("_".into(), KVS::default());
    let t = c.GetKVS("api", &d).unwrap();
    assert_eq!(t[0].KVS.Get("requests_max"), "0");
}

#[test]
fn del_kvs_resets_keys_and_removes_targets() {
    let _e = clean();
    let mut c = config::New();
    set(&mut c, &format!("{MULTI}:one endpoint=http://one auth_token=tok")).unwrap();
    c.DelKVS(&format!("{MULTI}:one auth_token")).unwrap();
    assert_eq!(c.kv(MULTI, "one").Get("auth_token"), "", "keys with a default are reset to it");
    assert_eq!(c.kv(MULTI, "one").Get("endpoint"), "http://one");
    c.DelKVS(&format!("{MULTI}:one")).unwrap();
    assert!(c.sub(MULTI).get("one").is_none());
}

#[test]
fn del_kvs_failures_and_unknown_sub_systems() {
    let _e = clean();
    let mut c = config::New();
    let err = c.DelKVS(&format!("{MULTI}:ghost")).unwrap_err();
    assert!(err.downcast_ref::<config::ErrConfigNotFound>().is_some(), "{err}");
    assert!(err.to_string().contains("already deleted or does not exist"));
    set(&mut c, &format!("{MULTI}:one endpoint=http://one")).unwrap();
    let err = c.DelKVS(&format!("{MULTI}:one nosuchkey")).unwrap_err();
    assert!(err.downcast_ref::<config::ErrConfigNotFound>().is_some());
    // an unknown sub-system is removed without complaint when named alone
    c.insert("legacy_thing".into(), HashMap::new());
    c.DelKVS("legacy_thing").unwrap();
    assert!(!c.contains_key("legacy_thing"));
    // but it is an error with arguments
    assert!(c.DelKVS("legacy_thing x").is_err());
    assert!(c.DelKVS("").is_err());
    // a key without a default is deleted
    let mut extra = config::New();
    extra.get_mut(MULTI).unwrap().insert("o".into(), kvs(&[("endpoint", "e"), ("zzz", "1")]));
    extra.DelKVS(&format!("{MULTI}:o zzz")).unwrap();
    assert!(!extra.kv(MULTI, "o").Lookup("zzz").1);
}

#[test]
fn config_merge_fills_defaults_and_removes_deleted_keys() {
    let _e = clean();
    let mut c = Config::default();
    c.insert("api".into(), HashMap::from([("_".to_string(), kvs(&[("requests_max", "9"), ("replication_workers", "3")]))]));
    // crawler is a known sub-system again (it is part of the list), so it is kept as is
    c.insert("crawler".into(), HashMap::from([("_".to_string(), kvs(&[("delay", "5")]))]));
    // a sub-system that no longer exists is dropped
    c.insert("gone".into(), HashMap::from([("_".to_string(), kvs(&[("x", "1")]))]));
    let m = c.Merge();
    assert_eq!(m.kv("api", "_").Get("requests_max"), "9");
    assert_eq!(m.kv("api", "_").Get("cluster_deadline"), "10s", "defaults are added");
    assert!(!m.kv("api", "_").Lookup("replication_workers").1, "deleted keys are removed");
    assert_eq!(m.kv("crawler", "_").Get("delay"), "5");
    assert!(!m.contains_key("gone"));
    assert_eq!(config::renamedSubsys["crawler"], "scanner");
    assert_eq!(config::deletedSubSysKeys["api"], vec!["replication_workers", "replication_failed_workers"]);
}

#[test]
fn config_merge_with_moves_renamed_sub_systems() {
    let _e = clean();
    let mut c = Config::default();
    c.insert("oldscanner".into(), HashMap::from([("_".to_string(), kvs(&[("delay", "5")]))]));
    c.insert("gone".into(), HashMap::from([("_".to_string(), kvs(&[("x", "1")]))]));
    let renames = HashMap::from([("oldscanner".to_string(), "scanner".to_string())]);
    let deleted = HashMap::from([("scanner".to_string(), vec!["idle_speed".to_string()])]);
    let m = c.MergeWith(&renames, &deleted);
    assert_eq!(m.kv("scanner", "_").Get("delay"), "5", "the stored value of the old name wins");
    assert_eq!(m.kv("scanner", "_").Get("speed"), "default", "the defaults of the new name are added");
    assert!(!m.kv("scanner", "_").Lookup("idle_speed").1, "keys deleted from the new sub-system are removed");
    assert!(!m.contains_key("gone") && !m.contains_key("oldscanner"));
}

#[test]
fn config_clone_is_deep() {
    let _e = clean();
    let mut c = config::New();
    set(&mut c, "api requests_max=2").unwrap();
    let mut copy = c.Clone();
    assert_eq!(copy.kv("api", "_").Get("requests_max"), "2");
    copy.get_mut("api").unwrap().get_mut("_").unwrap().Set("requests_max", "99");
    assert_eq!(c.kv("api", "_").Get("requests_max"), "2");
}

#[test]
fn new_config_has_every_sub_system_with_its_defaults() {
    let _e = clean();
    let c = config::New();
    for s in config::SubSystems.ToSlice() {
        assert!(c.sub(&s).contains_key("_"), "{s}");
    }
    assert_eq!(c.kv("api", "_").Get("requests_max"), "0");
    assert_eq!(c.kv("heal", "_").Get("bitrotscan"), "off");
}

#[test]
fn check_valid_keys_function() {
    let ok = kvs(&[("a", "1"), ("comment", "c"), ("old", "x")]);
    let valid = kvs(&[("a", "")]);
    config::CheckValidKeys("api", &ok, &valid, &["old"]).unwrap();
    let bad = kvs(&[("a", "1"), ("zzz", "secret")]);
    let err = config::CheckValidKeys("api", &bad, &valid, &[]).unwrap_err().to_string();
    assert!(err.contains("invalid keys (zzz) for 'api'"), "{err}");
    assert!(!err.contains("secret"), "values never appear in the error");
}

#[test]
fn check_valid_keys_method_validates_stored_keys_and_env() {
    let _e = clean();
    let mut c = config::New();
    c.CheckValidKeys("api", &[]).unwrap();
    c.get_mut("api").unwrap().get_mut("_").unwrap().Set("bogus", "v");
    let err = c.CheckValidKeys("api", &[]).unwrap_err().to_string();
    assert!(err.contains("found invalid keys (bogus) for 'api:_'"), "{err}");
    c.CheckValidKeys("api", &["bogus".to_string()]).unwrap_err(); // deprecated list only excludes valid keys
    let err = c.CheckValidKeys("nosuch", &[]).unwrap_err().to_string();
    assert!(err.contains("Subsystem nosuch does not exist"));
}

#[test]
fn check_valid_keys_method_rejects_unknown_env_vars() {
    let _e = env_with(&[("S3LITE_API_NOT_A_KEY", "1")]);
    let c = config::New();
    let err = c.CheckValidKeys("api", &[]).unwrap_err().to_string();
    assert!(err.contains("environment variables are unknown: S3LITE_API_NOT_A_KEY"), "{err}");
    drop(_e);
    // multi-target: S3LITE_NOTIFY_WEBHOOK_ENDPOINT_<target> is valid, a stray suffix on an unknown key is not
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_ENDPOINT_primary", "http://x"), ("S3LITE_NOTIFY_WEBHOOK_ENDPOINT", "http://d")]);
    config::New().CheckValidKeys(MULTI, &[]).unwrap();
    drop(_e);
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_BOGUS_primary", "x")]);
    assert!(config::New().CheckValidKeys(MULTI, &[]).is_err());
}

#[test]
fn env_var_names() {
    assert_eq!(config::getEnvVarName("api", "_", "requests_max"), "S3LITE_API_REQUESTS_MAX");
    assert_eq!(config::getEnvVarName("notify_webhook", "one", "endpoint"), "S3LITE_NOTIFY_WEBHOOK_ENDPOINT_one");
}

#[test]
fn available_targets_merge_store_and_env() {
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_ENDPOINT_envone", "http://e"), ("S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN_envtwo", "t")]);
    let mut c = config::New();
    c.get_mut(MULTI).unwrap().insert("stored".into(), kvs(&[("endpoint", "http://s")]));
    let t = c.GetAvailableTargets(MULTI).unwrap();
    assert_eq!(t, vec!["_", "envone", "envtwo", "stored"]);
    assert_eq!(c.GetAvailableTargets("api").unwrap(), vec!["_"], "single-target sub-systems have only the default");
    let err = c.GetAvailableTargets("nosuch").unwrap_err().to_string();
    assert!(err.contains("Subsystem nosuch does not exist"));
}

#[test]
fn targets_named_in_either_spelling_are_found_once() {
    let _e = env_with(&[
        ("MINIO_NOTIFY_WEBHOOK_ENDPOINT_legacy", "http://l"),
        ("S3LITE_NOTIFY_WEBHOOK_ENDPOINT_both", "http://p"),
        ("MINIO_NOTIFY_WEBHOOK_ENDPOINT_both", "http://l"),
    ]);
    let t = config::New().GetAvailableTargets(MULTI).unwrap();
    assert_eq!(t, vec!["_", "both", "legacy"], "dynamic target names work with both prefixes, once each");
}

#[test]
fn resolve_config_param_precedence() {
    let _e = clean();
    let mut c = Config::default();
    // unsupported sub-system and unknown key
    assert_eq!(c.ResolveConfigParam("api", "_", "requests_max", false).1, config::ValueSourceAbsent);
    assert_eq!(c.ResolveConfigParam(SECRETS, "_", "nosuchkey", false).1, config::ValueSourceAbsent);
    // default, then stored, then env
    let (v, src, red) = c.ResolveConfigParam(SECRETS, "", "client_id", false);
    assert_eq!((v.as_str(), src, red), ("", config::ValueSourceDef, false));
    c.insert(SECRETS.to_string(), HashMap::from([("_".to_string(), kvs(&[("client_id", "from-store")]))]));
    assert_eq!(c.ResolveConfigParam(SECRETS, "_", "client_id", false), ("from-store".to_string(), config::ValueSourceCfg, false));
    drop(_e);
    let _e = env_with(&[("S3LITE_IDENTITY_OPENID_CLIENT_ID", "from-env")]);
    assert_eq!(c.ResolveConfigParam(SECRETS, "_", "client_id", false), ("from-env".to_string(), config::ValueSourceEnv, false));
    // the comment key is always resolvable
    assert_eq!(c.ResolveConfigParam(SECRETS, "_", "comment", false).1, config::ValueSourceDef);
    // a secret is redacted on request, whatever its source
    let (v, src, red) = c.ResolveConfigParam(SECRETS, "_", "client_secret", true);
    assert_eq!((v.as_str(), src, red), ("", config::ValueSourceDef, true));
}

#[test]
fn resolved_params_list_sources_and_skip_redacted_secrets() {
    let _e = clean();
    let mut c = config::New();
    let err = c.GetResolvedConfigParams("api", "_", false).unwrap_err().to_string();
    assert!(err.contains("unsupported subsystem"));
    c.get_mut(SECRETS).unwrap().get_mut("_").unwrap().Set("client_id", "cid");
    c.get_mut(SECRETS).unwrap().get_mut("_").unwrap().Set("comment", "hello");
    let r = c.GetResolvedConfigParams(SECRETS, "_", true).unwrap();
    let keys: Vec<_> = r.iter().map(|k| k.Key.as_str()).collect();
    assert_eq!(keys, vec!["enable", "client_id", "comment"], "the secret is skipped, the comment appended");
    assert_eq!(r[1].Value, "cid");
    assert_eq!(r[1].Src, config::ValueSourceCfg);
    assert_eq!(r[0].Src, ValueSource(1), "values equal to the default report the default source");
    let all = c.GetResolvedConfigParams(SECRETS, "_", false).unwrap();
    assert!(all.iter().any(|k| k.Key == "client_secret"));
}

#[test]
fn subsys_info_reports_config_defaults_and_env() {
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_ENDPOINT", "http://env"), ("S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN", "tok")]);
    let mut c = config::New();
    c.get_mut(MULTI).unwrap().insert("t1".into(), kvs(&[("endpoint", "http://t1"), ("auth_token", "sec")]));
    let all = c.GetSubsysInfo(MULTI, "", false).unwrap();
    assert_eq!(all.len(), 2);
    let t1 = all.iter().find(|i| i.Target == "t1").unwrap();
    assert_eq!(t1.Config.Get("auth_token"), "sec");
    assert!(t1.Defaults.Lookup("comment").1, "the comment key is added to the defaults");
    let def = all.iter().find(|i| i.Target == "_").unwrap();
    assert_eq!(def.EnvMap["endpoint"].Value, "http://env");
    assert_eq!(def.EnvMap["endpoint"].Name, "S3LITE_NOTIFY_WEBHOOK_ENDPOINT");
    // redaction hides the secret in the store and in the env map
    let red = c.GetSubsysInfo(MULTI, "t1", true).unwrap();
    assert_eq!(red.len(), 1);
    assert!(!red[0].Config.Lookup("auth_token").1);
    let red_def = c.GetSubsysInfo(MULTI, "_", true).unwrap();
    assert!(!red_def[0].EnvMap.contains_key("auth_token"));
    assert!(red_def[0].EnvMap.contains_key("endpoint"));
    let err = c.GetSubsysInfo(MULTI, "nope", false).unwrap_err().to_string();
    assert!(err.contains("there is no target `nope`"), "{err}");
    assert!(c.GetSubsysInfo("nosuch", "", false).is_err());
}

#[test]
fn subsys_info_writes_the_config_text() {
    let _e = env_with(&[("S3LITE_NOTIFY_WEBHOOK_ENDPOINT", "http://env")]);
    let mut c = config::New();
    c.get_mut(MULTI).unwrap().insert("t1".into(), kvs(&[("enable", "on"), ("endpoint", "http://t1"), ("unknown", "x")]));
    let info = c.GetSubsysInfo(MULTI, "t1", false).unwrap();
    let mut out = String::new();
    info[0].WriteTo(&mut out, false);
    assert_eq!(out, "notify_webhook:t1 endpoint=http://t1 \n", "enable=on is implied, unknown keys are dropped");
    let mut off = String::new();
    info[0].WriteTo(&mut off, true);
    assert!(off.starts_with("# notify_webhook:t1 "), "{off}");
    let def = c.GetSubsysInfo(MULTI, "_", false).unwrap();
    let mut with_env = String::new();
    def[0].WriteTo(&mut with_env, false);
    assert!(with_env.starts_with("# S3LITE_NOTIFY_WEBHOOK_ENDPOINT=http://env\nnotify_webhook "), "{with_env}");
    let mut envs = String::new();
    def[0].AddEnvString(&mut envs);
    assert_eq!(envs, "# S3LITE_NOTIFY_WEBHOOK_ENDPOINT=http://env\n");
}

#[test]
fn hidden_empty_keys_are_not_written() {
    let _e = clean();
    let mut c = config::New();
    let defaults = kvs(&[("endpoint", "")]);
    let info = config::SubsysInfo {
        SubSys: "api".into(),
        Target: "_".into(),
        Defaults: config::KVS(vec![config::KV { Key: "hidden".into(), Value: String::new(), HiddenIfEmpty: true }, defaults.0[0].clone()]),
        Config: kvs(&[("hidden", ""), ("endpoint", "")]),
        EnvMap: HashMap::new(),
    };
    let mut out = String::new();
    info.WriteTo(&mut out, false);
    assert_eq!(out, "api endpoint= \n");
    c.clear();
    assert!(c.is_empty());
}

#[test]
fn redact_sensitive_info_masks_sensitive_values_only() {
    let _e = clean();
    let mut c = config::New();
    c.get_mut(MULTI).unwrap().insert("t1".into(), kvs(&[("endpoint", "http://secret-host"), ("auth_token", "")]));
    c.get_mut(SECRETS).unwrap().insert("_".into(), kvs(&[("client_id", "visible"), ("client_secret", "hidden")]));
    let red = c.RedactSensitiveInfo();
    assert_eq!(red.kv(MULTI, "t1").Get("endpoint"), "*redacted*");
    assert_eq!(red.kv(MULTI, "t1").Get("auth_token"), "", "empty values are left alone");
    assert_eq!(red.kv(SECRETS, "_").Get("client_id"), "visible");
    assert_eq!(red.kv(SECRETS, "_").Get("client_secret"), "*redacted*");
    assert_eq!(c.kv(SECRETS, "_").Get("client_secret"), "hidden", "the original is untouched");
}

#[test]
fn value_source_constants_are_ordered() {
    assert_eq!(config::ValueSourceAbsent, ValueSource(0));
    assert_eq!(config::ValueSourceDef, ValueSource(1));
    assert_eq!(config::ValueSourceCfg, ValueSource(2));
    assert_eq!(config::ValueSourceEnv, ValueSource(3));
    assert_eq!(ValueSource::default(), config::ValueSourceAbsent);
}
