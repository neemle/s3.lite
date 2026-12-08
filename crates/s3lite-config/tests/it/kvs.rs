//! KV / KVS / Config model: lookups, edits, text and JSON forms.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{self, Config, KV, KVS};
use std::collections::HashMap;

#[test]
fn kv_string_quotes_values_with_spaces_only() {
    let kv = KV { key: "k".into(), value: "plain".into(), ..Default::default() };
    assert_eq!(kv.string(), "k=plain");
    assert_eq!(kv.to_string(), "k=plain");
    let spaced = KV { key: "k".into(), value: "two words".into(), ..Default::default() };
    assert_eq!(spaced.string(), "k=\"two words\"");
    let tab = KV { key: "k".into(), value: "a\tb".into(), ..Default::default() };
    assert_eq!(tab.string(), "k=\"a\tb\"");
    assert_eq!(KV::default().string(), "=");
}

#[test]
fn kvs_set_get_delete_lookup() {
    let mut kvs = KVS::default();
    assert!(kvs.empty());
    kvs.set("a", "1");
    kvs.set("b", "2");
    kvs.set("a", "3"); // replaces in place, keeps the position
    assert_eq!(kvs.len(), 2);
    assert_eq!(kvs.get_value("a"), "3");
    assert_eq!(kvs.get_value("missing"), "");
    assert_eq!(kvs.lookup("b"), ("2".to_string(), true));
    assert_eq!(kvs.lookup("c"), (String::new(), false));
    let (kv, ok) = kvs.lookup_kv("b");
    assert!(ok);
    assert_eq!(kv.value, "2");
    assert!(!kvs.lookup_kv("c").1);
    kvs.delete("missing");
    assert_eq!(kvs.len(), 2);
    kvs.delete("a");
    assert_eq!(kvs.string(), "b=2 ");
    assert!(!kvs.empty());
    assert_eq!(kvs.duplicate(), kvs);
}

#[test]
fn kvs_get_with_default_and_keys() {
    let defaults = kvs(&[("x", "dx"), ("y", "dy")]);
    let test_kvs = kvs(&[("x", ""), ("y", "set")]);
    assert_eq!(test_kvs.get_with_default("x", &defaults), "dx");
    assert_eq!(test_kvs.get_with_default("y", &defaults), "set");
    assert_eq!(test_kvs.get_with_default("z", &defaults), "");
    assert_eq!(test_kvs.key_list(), vec!["x", "y", "comment"], "the comment key is appended when absent");
    let with_comment = kvs(&[("comment", "c"), ("x", "1")]);
    assert_eq!(with_comment.key_list(), vec!["comment", "x"]);
    assert_eq!(test_kvs.to_string(), "x= y=set ");
}

#[test]
fn kvs_json_round_trip_and_null_forms() {
    let test_kvs = kvs(&[("a", "1"), ("b", "two words")]);
    let json = serde_json::to_string(&test_kvs).unwrap();
    assert_eq!(json, r#"[{"key":"a","value":"1"},{"key":"b","value":"two words"}]"#);
    let back: KVS = serde_json::from_str(&json).unwrap();
    assert_eq!(back, test_kvs);
    // The reference writes a nil KVS as null and reads null as an empty list
    assert_eq!(serde_json::to_string(&KVS::default()).unwrap(), "null");
    let empty: KVS = serde_json::from_str("null").unwrap();
    assert!(empty.empty());
    let hidden = KV { key: "k".into(), value: "v".into(), hidden_if_empty: true };
    let back: KV = serde_json::from_str(&serde_json::to_string(&hidden).unwrap()).unwrap();
    assert!(!back.hidden_if_empty, "HiddenIfEmpty is not part of the wire form");
}

#[test]
fn config_json_round_trip() {
    let _e = clean();
    let mut config = Config::default();
    config.insert("api".into(), HashMap::from([("_".to_string(), kvs(&[("requests_max", "5")]))]));
    config.insert("heal".into(), HashMap::from([("_".to_string(), KVS::default())]));
    let json = serde_json::to_string(&config).unwrap();
    assert!(json.contains(r#""heal":{"_":null}"#), "{json}");
    let back: Config = serde_json::from_str(&json).unwrap();
    assert_eq!(back, config);
}

#[test]
fn config_kv_and_sub_default_to_empty() {
    let mut config = Config::default();
    config.insert("api".into(), HashMap::from([("_".to_string(), kvs(&[("a", "1")]))]));
    assert_eq!(config.kv("api", "_").get_value("a"), "1");
    assert!(config.kv("api", "other").empty());
    assert!(config.kv("nope", "_").empty());
    assert_eq!(config.sub("api").len(), 1);
    assert!(config.sub("nope").is_empty());
}

#[test]
fn merge_adds_env_targets_and_keeps_stored_ones() {
    let _e = env_with(&[("S3L_MERGE_TEST_A", "x"), ("S3L_MERGE_TEST_B", "y")]);
    let stored = HashMap::from([("zz".to_string(), kvs(&[("k", "v")]))]);
    let defaults = kvs(&[("k", "default")]);
    let merged = config::merge(&stored, "S3L_MERGE_TEST", &defaults);
    assert_eq!(merged["zz"].get_value("k"), "v");
    assert_eq!(merged["A"].get_value("k"), "default", "the target is the env name suffix");
    assert_eq!(merged["B"].get_value("k"), "default");
}

#[test]
fn merge_maps_the_bare_env_name_to_the_default_target() {
    let _e = env_with(&[("S3L_MERGE_EXACT", "x")]);
    let merged = config::merge(&HashMap::new(), "S3L_MERGE_EXACT", &kvs(&[("k", "d")]));
    assert_eq!(merged.len(), 1);
    assert_eq!(merged["_"].get_value("k"), "d");
}

#[test]
fn del_from_and_read_config_skip_comments_and_blank_lines() {
    let _e = clean();
    let mut test_config = config::new();
    let text = "# a comment\n\napi requests_max=7\ncompression enable=on extensions=.txt\n";
    let dyn_only = test_config.read_config(&mut text.as_bytes()).unwrap();
    assert!(dyn_only, "api and compression are dynamic sub-systems");
    assert_eq!(test_config.kv("api", "_").get_value("requests_max"), "7");
    assert_eq!(test_config.kv("compression", "_").get_value("extensions"), ".txt");
    test_config.del_from(&mut "# skip\n\napi requests_max\n".as_bytes()).unwrap();
    assert_eq!(test_config.kv("api", "_").get_value("requests_max"), "0", "a deleted key falls back to its default");
    let error = test_config.del_from(&mut "api nokey\n".as_bytes()).unwrap_err();
    assert!(error.to_string().contains("doesn't exist"), "{error}");
}

#[test]
fn read_config_reports_non_dynamic_sub_systems() {
    let _e = clean();
    let mut test_config = config::new();
    assert!(!test_config.read_config(&mut "site name=abc\n".as_bytes()).unwrap());
    assert_eq!(test_config.kv("site", "_").get_value("name"), "abc");
    assert!(test_config.read_config(&mut "bogus x=1\n".as_bytes()).is_err());
    let mut broken: &[u8] = &[0xff, 0xfe, b'\n'];
    assert!(test_config.read_config(&mut broken).is_err(), "invalid utf-8 is an io error");
    let mut broken: &[u8] = &[0xff, 0xfe, b'\n'];
    assert!(test_config.del_from(&mut broken).is_err());
    let mut broken: &[u8] = &[0xff, 0xfe, b'\n'];
    assert!(config::parse_config_target_id(&mut broken).is_err());
}

#[test]
fn parse_config_target_id_collects_targets() {
    let ids = config::parse_config_target_id(&mut "# c\n\nnotify_webhook:one endpoint=x\nnotify_webhook:two endpoint=y\napi x=1\n".as_bytes()).unwrap();
    assert_eq!(ids.len(), 3);
    assert!(ids["one"] && ids["two"] && ids["_"]);
    let error = config::parse_config_target_id(&mut "nosuch x=1\n".as_bytes()).unwrap_err();
    assert!(error.to_string().contains("unknown sub-system"), "{error}");
}

#[test]
fn get_sub_sys_splits_the_target() {
    let (sub, inputs, tgt, error) = config::get_sub_sys("notify_webhook:primary endpoint=x");
    assert!(error.is_none());
    assert_eq!((sub.as_str(), tgt.as_str()), ("notify_webhook", "primary"));
    assert_eq!(inputs, vec!["notify_webhook:primary", "endpoint=x"]);
    let (_, _, tgt, error) = config::get_sub_sys("api");
    assert!(error.is_none());
    assert_eq!(tgt, "_");
    let (_, _, _, error) = config::get_sub_sys("");
    assert!(error.unwrap().to_string().contains("cannot be empty"));
    let (sub, _, _, error) = config::get_sub_sys("nosuch x=1");
    assert_eq!(sub, "nosuch");
    assert!(error.unwrap().to_string().contains("unknown sub-system"));
    let (_, _, _, error) = config::get_sub_sys("api:two x=1");
    assert!(error.unwrap().to_string().contains("only supports single target"));
}

#[test]
fn kv_fields_cuts_the_input_at_known_keys() {
    let keys: Vec<String> = ["endpoint", "auth_token", "comment"].iter().map(std::string::ToString::to_string).collect();
    let got = config::kv_fields("auth_token=a b endpoint=http://x comment=hi", &keys);
    assert_eq!(got, vec!["auth_token=a b", "endpoint=http://x", "comment=hi"]);
    assert!(config::kv_fields("nothing here", &keys).is_empty());
    assert!(config::kv_fields("", &keys).is_empty());
}

#[test]
fn invalid_key_names_lists_names_never_values() {
    let k = kvs(&[("a", "secret1"), ("b", "secret2")]);
    assert_eq!(config::invalid_key_names(&k), "a, b");
    assert_eq!(config::invalid_key_names(&KVS::default()), "");
}

#[test]
fn config_error_types() {
    let test_error: config::ErrConfigGeneric = config::error("boom".to_string());
    assert_eq!(test_error.error(), "boom");
    assert_eq!(test_error.to_string(), "boom");
    let n: config::ErrConfigNotFound = config::error("missing".to_string());
    assert_eq!(n.error(), "missing");
    assert_eq!(n.to_string(), "missing");
    let mut g2 = config::ErrConfigGeneric::default();
    g2.set_msg("later".to_string());
    assert_eq!(g2.msg, "later");
    let test_errorf = config::errorf("formatted");
    assert_eq!(test_errorf.to_string(), "formatted");
    assert!(test_errorf.downcast_ref::<config::ErrConfigGeneric>().is_some());
}
