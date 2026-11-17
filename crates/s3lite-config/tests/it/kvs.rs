//! KV / KVS / Config model: lookups, edits, text and JSON forms.
use crate::common::{clean, env_with, kvs};
use s3lite_config::internal::config::{self, Config, KV, KVS};
use std::collections::HashMap;

#[test]
fn kv_string_quotes_values_with_spaces_only() {
    let kv = KV { Key: "k".into(), Value: "plain".into(), ..Default::default() };
    assert_eq!(kv.String(), "k=plain");
    assert_eq!(kv.to_string(), "k=plain");
    let spaced = KV { Key: "k".into(), Value: "two words".into(), ..Default::default() };
    assert_eq!(spaced.String(), "k=\"two words\"");
    let tab = KV { Key: "k".into(), Value: "a\tb".into(), ..Default::default() };
    assert_eq!(tab.String(), "k=\"a\tb\"");
    assert_eq!(KV::default().String(), "=");
}

#[test]
fn kvs_set_get_delete_lookup() {
    let mut s = KVS::default();
    assert!(s.Empty());
    s.Set("a", "1");
    s.Set("b", "2");
    s.Set("a", "3"); // replaces in place, keeps the position
    assert_eq!(s.len(), 2);
    assert_eq!(s.Get("a"), "3");
    assert_eq!(s.Get("missing"), "");
    assert_eq!(s.Lookup("b"), ("2".to_string(), true));
    assert_eq!(s.Lookup("c"), (String::new(), false));
    let (kv, ok) = s.LookupKV("b");
    assert!(ok);
    assert_eq!(kv.Value, "2");
    assert!(!s.LookupKV("c").1);
    s.Delete("missing");
    assert_eq!(s.len(), 2);
    s.Delete("a");
    assert_eq!(s.String(), "b=2 ");
    assert!(!s.Empty());
    assert_eq!(s.Clone(), s);
}

#[test]
fn kvs_get_with_default_and_keys() {
    let defaults = kvs(&[("x", "dx"), ("y", "dy")]);
    let s = kvs(&[("x", ""), ("y", "set")]);
    assert_eq!(s.GetWithDefault("x", &defaults), "dx");
    assert_eq!(s.GetWithDefault("y", &defaults), "set");
    assert_eq!(s.GetWithDefault("z", &defaults), "");
    assert_eq!(s.Keys(), vec!["x", "y", "comment"], "the comment key is appended when absent");
    let with_comment = kvs(&[("comment", "c"), ("x", "1")]);
    assert_eq!(with_comment.Keys(), vec!["comment", "x"]);
    assert_eq!(s.to_string(), "x= y=set ");
}

#[test]
fn kvs_json_round_trip_and_null_forms() {
    let s = kvs(&[("a", "1"), ("b", "two words")]);
    let json = serde_json::to_string(&s).unwrap();
    assert_eq!(json, r#"[{"key":"a","value":"1"},{"key":"b","value":"two words"}]"#);
    let back: KVS = serde_json::from_str(&json).unwrap();
    assert_eq!(back, s);
    // Go writes a nil KVS as null and reads null as an empty list
    assert_eq!(serde_json::to_string(&KVS::default()).unwrap(), "null");
    let empty: KVS = serde_json::from_str("null").unwrap();
    assert!(empty.Empty());
    let hidden = KV { Key: "k".into(), Value: "v".into(), HiddenIfEmpty: true };
    let back: KV = serde_json::from_str(&serde_json::to_string(&hidden).unwrap()).unwrap();
    assert!(!back.HiddenIfEmpty, "HiddenIfEmpty is not part of the wire form");
}

#[test]
fn config_json_round_trip() {
    let _e = clean();
    let mut c = Config::default();
    c.insert("api".into(), HashMap::from([("_".to_string(), kvs(&[("requests_max", "5")]))]));
    c.insert("heal".into(), HashMap::from([("_".to_string(), KVS::default())]));
    let json = serde_json::to_string(&c).unwrap();
    assert!(json.contains(r#""heal":{"_":null}"#), "{json}");
    let back: Config = serde_json::from_str(&json).unwrap();
    assert_eq!(back, c);
}

#[test]
fn config_kv_and_sub_default_to_empty() {
    let mut c = Config::default();
    c.insert("api".into(), HashMap::from([("_".to_string(), kvs(&[("a", "1")]))]));
    assert_eq!(c.kv("api", "_").Get("a"), "1");
    assert!(c.kv("api", "other").Empty());
    assert!(c.kv("nope", "_").Empty());
    assert_eq!(c.sub("api").len(), 1);
    assert!(c.sub("nope").is_empty());
}

#[test]
fn merge_adds_env_targets_and_keeps_stored_ones() {
    let _e = env_with(&[("S3L_MERGE_TEST_A", "x"), ("S3L_MERGE_TEST_B", "y")]);
    let stored = HashMap::from([("zz".to_string(), kvs(&[("k", "v")]))]);
    let defaults = kvs(&[("k", "default")]);
    let merged = config::Merge(&stored, "S3L_MERGE_TEST", &defaults);
    assert_eq!(merged["zz"].Get("k"), "v");
    assert_eq!(merged["A"].Get("k"), "default", "the target is the env name suffix");
    assert_eq!(merged["B"].Get("k"), "default");
}

#[test]
fn merge_maps_the_bare_env_name_to_the_default_target() {
    let _e = env_with(&[("S3L_MERGE_EXACT", "x")]);
    let merged = config::Merge(&HashMap::new(), "S3L_MERGE_EXACT", &kvs(&[("k", "d")]));
    assert_eq!(merged.len(), 1);
    assert_eq!(merged["_"].Get("k"), "d");
}

#[test]
fn del_from_and_read_config_skip_comments_and_blank_lines() {
    let _e = clean();
    let mut c = config::New();
    let text = "# a comment\n\napi requests_max=7\ncompression enable=on extensions=.txt\n";
    let dyn_only = c.ReadConfig(&mut text.as_bytes()).unwrap();
    assert!(dyn_only, "api and compression are dynamic sub-systems");
    assert_eq!(c.kv("api", "_").Get("requests_max"), "7");
    assert_eq!(c.kv("compression", "_").Get("extensions"), ".txt");
    c.DelFrom(&mut "# skip\n\napi requests_max\n".as_bytes()).unwrap();
    assert_eq!(c.kv("api", "_").Get("requests_max"), "0", "a deleted key falls back to its default");
    let err = c.DelFrom(&mut "api nokey\n".as_bytes()).unwrap_err();
    assert!(err.to_string().contains("doesn't exist"), "{err}");
}

#[test]
fn read_config_reports_non_dynamic_sub_systems() {
    let _e = clean();
    let mut c = config::New();
    assert!(!c.ReadConfig(&mut "site name=abc\n".as_bytes()).unwrap());
    assert_eq!(c.kv("site", "_").Get("name"), "abc");
    assert!(c.ReadConfig(&mut "bogus x=1\n".as_bytes()).is_err());
    let mut broken: &[u8] = &[0xff, 0xfe, b'\n'];
    assert!(c.ReadConfig(&mut broken).is_err(), "invalid utf-8 is an io error");
    let mut broken: &[u8] = &[0xff, 0xfe, b'\n'];
    assert!(c.DelFrom(&mut broken).is_err());
    let mut broken: &[u8] = &[0xff, 0xfe, b'\n'];
    assert!(config::ParseConfigTargetID(&mut broken).is_err());
}

#[test]
fn parse_config_target_id_collects_targets() {
    let ids = config::ParseConfigTargetID(&mut "# c\n\nnotify_webhook:one endpoint=x\nnotify_webhook:two endpoint=y\napi x=1\n".as_bytes()).unwrap();
    assert_eq!(ids.len(), 3);
    assert!(ids["one"] && ids["two"] && ids["_"]);
    let err = config::ParseConfigTargetID(&mut "nosuch x=1\n".as_bytes()).unwrap_err();
    assert!(err.to_string().contains("unknown sub-system"), "{err}");
}

#[test]
fn get_sub_sys_splits_the_target() {
    let (sub, inputs, tgt, err) = config::GetSubSys("notify_webhook:primary endpoint=x");
    assert!(err.is_none());
    assert_eq!((sub.as_str(), tgt.as_str()), ("notify_webhook", "primary"));
    assert_eq!(inputs, vec!["notify_webhook:primary", "endpoint=x"]);
    let (_, _, tgt, err) = config::GetSubSys("api");
    assert!(err.is_none());
    assert_eq!(tgt, "_");
    let (_, _, _, err) = config::GetSubSys("");
    assert!(err.unwrap().to_string().contains("cannot be empty"));
    let (sub, _, _, err) = config::GetSubSys("nosuch x=1");
    assert_eq!(sub, "nosuch");
    assert!(err.unwrap().to_string().contains("unknown sub-system"));
    let (_, _, _, err) = config::GetSubSys("api:two x=1");
    assert!(err.unwrap().to_string().contains("only supports single target"));
}

#[test]
fn kv_fields_cuts_the_input_at_known_keys() {
    let keys: Vec<String> = ["endpoint", "auth_token", "comment"].iter().map(std::string::ToString::to_string).collect();
    let got = config::kvFields("auth_token=a b endpoint=http://x comment=hi", &keys);
    assert_eq!(got, vec!["auth_token=a b", "endpoint=http://x", "comment=hi"]);
    assert!(config::kvFields("nothing here", &keys).is_empty());
    assert!(config::kvFields("", &keys).is_empty());
}

#[test]
fn invalid_key_names_lists_names_never_values() {
    let k = kvs(&[("a", "secret1"), ("b", "secret2")]);
    assert_eq!(config::invalidKeyNames(&k), "a, b");
    assert_eq!(config::invalidKeyNames(&KVS::default()), "");
}

#[test]
fn config_error_types() {
    let g: config::ErrConfigGeneric = config::Error("boom".to_string());
    assert_eq!(g.Error(), "boom");
    assert_eq!(g.to_string(), "boom");
    let n: config::ErrConfigNotFound = config::Error("missing".to_string());
    assert_eq!(n.Error(), "missing");
    assert_eq!(n.to_string(), "missing");
    let mut g2 = config::ErrConfigGeneric::default();
    g2.setMsg("later".to_string());
    assert_eq!(g2.msg, "later");
    let e = config::Errorf("formatted");
    assert_eq!(e.to_string(), "formatted");
    assert!(e.downcast_ref::<config::ErrConfigGeneric>().is_some());
}
