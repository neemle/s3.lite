//! `pkg::set::StringSet`: construction from every accepted input, set algebra, matching, JSON.
use s3lite_s3client::set::*;
use std::collections::{BTreeSet, HashSet};

fn s(v: &[&str]) -> StringSet {
    create_string_set(v.to_vec())
}

#[test]
fn create_from_every_input_shape() {
    let owned: Vec<String> = vec!["b".into(), "a".into(), "a".into()];
    let expect = s(&["a", "b"]);
    assert_eq!(create_string_set(owned.clone()), expect);
    assert_eq!(create_string_set(&owned), expect);
    assert_eq!(create_string_set(&owned[..]), expect);
    assert_eq!(create_string_set(vec!["b", "a"]), expect);
    assert_eq!(create_string_set(&vec!["b", "a"]), expect);
    assert_eq!(create_string_set(&["b", "a"][..]), expect);
    assert_eq!(create_string_set(["b", "a"]), expect);
    assert_eq!(create_string_set(&["b", "a"]), expect);
    assert_eq!(create_string_set(["b".to_string(), "a".to_string()]), expect);
    assert_eq!(create_string_set(&["b".to_string(), "a".to_string()]), expect);
    let (a, b) = ("a".to_string(), "b".to_string());
    assert_eq!(create_string_set(vec![&a, &b]), expect);
    assert_eq!(create_string_set(&[&a, &b][..]), expect);
    assert_eq!(create_string_set("a"), s(&["a"]));
    assert_eq!(create_string_set("a".to_string()), s(&["a"]));
    assert_eq!(create_string_set(&a), s(&["a"]));
    let hs: HashSet<String> = ["a".to_string(), "b".to_string()].into_iter().collect();
    assert_eq!(create_string_set(&hs), expect);
    assert_eq!(create_string_set(hs), expect);
    let bs: BTreeSet<String> = ["a".to_string(), "b".to_string()].into_iter().collect();
    assert_eq!(create_string_set(&bs), expect);
    assert_eq!(create_string_set(bs), expect);
    assert_eq!(create_string_set(&expect), expect);
    assert_eq!(create_string_set(expect.clone()), expect);
    assert!(new_string_set().is_blank());
    assert_eq!(copy_string_set(&expect), expect);
    assert_eq!(expect.duplicate(), expect);
}

#[test]
fn basic_operations() {
    let mut set = new_string_set();
    set.add_entry("x");
    set.add_entry(String::from("y"));
    assert_eq!(set.length(), 2);
    assert!(set.includes("x") && set.includes(String::from("y")) && !set.includes("z"));
    set.remove_entries("x");
    set.remove_entries("missing");
    assert_eq!(set.to_slice(), vec!["y".to_string()]);
    assert_eq!(set.string(), "[y]");
    assert_eq!(format!("{}", s(&["b", "a"])), "[a b]");
    assert_eq!(set.len(), 1, "deref to the BTreeSet");
    set.insert("q".into());
    assert_eq!(set.iter().count(), 2);
}

#[test]
fn matching_and_mapping() {
    let set = s(&["abc", "abd", "xyz", "a"]);
    assert_eq!(set.prefix_match("ab"), s(&["abc", "abd"]));
    assert_eq!(set.match_("ab?"), s(&["abc", "abd"]));
    assert_eq!(set.match_("*z"), s(&["xyz"]));
    assert_eq!(set.match_("a*"), s(&["a", "abc", "abd"]));
    assert_eq!(set.match_("*b*"), s(&["abc", "abd"]));
    assert_eq!(set.match_("nomatch"), new_string_set());
    assert_eq!(set.match_("a**"), s(&["a", "abc", "abd"]));
    assert_eq!(set.func_match(|e, m| e.len() == m.len(), "xx"), new_string_set());
    assert_eq!(set.apply_func(str::to_uppercase), s(&["ABC", "ABD", "XYZ", "A"]));
}

#[test]
fn json_round_trip_and_leniency() {
    let set = s(&["b", "a"]);
    assert_eq!(set.marshal_json().unwrap(), br#"["a","b"]"#);
    assert_eq!(serde_json::to_string(&set).unwrap(), r#"["a","b"]"#);
    let mut got = new_string_set();
    got.unmarshal_json(br#"["a","b"]"#).unwrap();
    assert_eq!(got, set);
    got.unmarshal_json(br#""solo""#).unwrap();
    assert_eq!(got, s(&["solo"]));
    got.unmarshal_json(b"null").unwrap();
    assert!(got.is_blank());
    assert!(got.unmarshal_json(b"[1]").is_err());
    assert!(got.unmarshal_json(b"7").is_err());
    assert!(got.unmarshal_json(b"{").is_err());
    // serde Deserialize accepts the same shapes
    assert_eq!(serde_json::from_str::<StringSet>(r#""solo""#).unwrap(), s(&["solo"]));
    assert_eq!(serde_json::from_str::<StringSet>(r#"["a","b"]"#).unwrap(), set);
    assert_eq!(serde_json::from_str::<StringSet>("null").unwrap(), new_string_set());
    assert!(serde_json::from_str::<StringSet>("1").is_err());
    let opt: Option<StringSet> = serde_json::from_str(r#"["z"]"#).unwrap();
    assert_eq!(opt.unwrap(), s(&["z"]));
}

#[test]
fn iteration_and_collection() {
    let set = s(&["b", "a"]);
    let by_ref: Vec<&String> = (&set).into_iter().collect();
    assert_eq!(by_ref, vec!["a", "b"]);
    let owned: Vec<String> = set.clone().into_iter().collect();
    assert_eq!(owned, vec!["a", "b"]);
    assert_eq!(["a", "b"].into_iter().collect::<StringSet>(), set);
    assert_eq!(vec!["a".to_string(), "b".to_string()].into_iter().collect::<StringSet>(), set);
}
