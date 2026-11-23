use s3lite_kernel::domain::kernel::set::{Set, StringSet, copy_string_set, create_string_set, new_string_set};
use base64::Engine as _;
use std::collections::BTreeSet;

fn ss(texts: &[&str]) -> StringSet {
    create_string_set(texts.iter().copied())
}

#[test]
fn add_remove_contains_len() {
    let mut string_set = new_string_set();
    assert!(string_set.is_blank());
    assert_eq!(string_set.length(), 0);
    string_set.add_entry("b");
    string_set.add_entry(String::from("a"));
    string_set.add_entry("a"); // duplicate
    assert_eq!(string_set.length(), 2);
    assert!(string_set.includes("a") && string_set.includes("b") && !string_set.includes("c"));
    assert_eq!(string_set.to_slice(), vec!["a", "b"], "sorted order");
    string_set.remove_entries("a");
    string_set.remove_entries("missing");
    assert_eq!(string_set.to_slice(), vec!["b"]);
    assert!(!string_set.is_blank());
}

#[test]
fn set_algebra() {
    let string_set = ss(&["a", "b", "c"]);
    let set_bcd = ss(&["b", "c", "d"]);
    assert_eq!(string_set.intersection(&set_bcd), ss(&["b", "c"]));
    assert_eq!(string_set.difference(&set_bcd), ss(&["a"]));
    assert_eq!(set_bcd.difference(&string_set), ss(&["d"]));
    assert_eq!(string_set.union(&set_bcd), ss(&["a", "b", "c", "d"]));
    assert!(string_set.equals(ss(&["c", "b", "a"])));
    assert!(!string_set.equals(&set_bcd));
    assert!(string_set.intersection(new_string_set()).is_blank());
    assert_eq!(string_set.union(new_string_set()), string_set);
}

#[test]
fn func_match_and_apply_func() {
    let string_set = ss(&["foo", "bar", "baz"]);
    let func_match = string_set.func_match(|k, pat| k.starts_with(pat), "ba");
    assert_eq!(func_match, ss(&["bar", "baz"]));
    assert!(string_set.func_match(|_, _| false, "x").is_blank());
    assert_eq!(string_set.apply_func(str::to_uppercase), ss(&["FOO", "BAR", "BAZ"]));
    // collisions collapse
    assert_eq!(string_set.apply_func(|_| "x".to_string()), ss(&["x"]));
}

#[test]
fn clone_copy_and_formatting() {
    let string_set = ss(&["x", "y"]);
    let mut duplicate = string_set.duplicate();
    duplicate.add_entry("z");
    assert_eq!(string_set.length(), 2);
    assert_eq!(duplicate.length(), 3);
    assert_eq!(copy_string_set(&string_set), string_set);
    assert_eq!(string_set.string(), "[\"x\", \"y\"]");
    assert_eq!(format!("{string_set}"), "[\"x\", \"y\"]");
    assert_eq!(format!("{string_set:?}"), "[\"x\", \"y\"]");
    let set: Set<u8> = BTreeSet::from([2, 1]);
    assert_eq!(set.len(), 2);
}

#[test]
fn iteration_and_conversions() {
    let string_set = ss(&["b", "a"]);
    let by_ref: Vec<&String> = (&string_set).into_iter().collect();
    assert_eq!(by_ref, vec!["a", "b"]);
    let owned: Vec<String> = string_set.clone().into_iter().collect();
    assert_eq!(owned, vec!["a", "b"]);
    let collected: StringSet = vec!["q".to_string(), "p".to_string()].into_iter().collect();
    assert_eq!(collected.to_slice(), vec!["p", "q"]);
    assert_eq!(StringSet::from(vec!["z".to_string(), "z".to_string()]).length(), 1);
    // Deref gives the BTreeSet API, DerefMut the mutating one
    let mut keys = ss(&["k"]);
    assert_eq!(keys.iter().count(), 1);
    keys.insert("j".to_string());
    assert_eq!(keys.first().map(String::as_str), Some("j"));
    assert_eq!(string_set.as_ref(), &string_set);
}

#[test]
fn json_roundtrip_and_lenient_decoding() {
    let string_set = ss(&["b", "a"]);
    assert_eq!(string_set.marshal_json().unwrap(), br#"["a","b"]"#);
    assert_eq!(serde_json::to_string(&string_set).unwrap(), r#"["a","b"]"#);
    let mut decoded = new_string_set();
    decoded.unmarshal_json(br#"["x","y","x"]"#).unwrap();
    assert_eq!(decoded, ss(&["x", "y"]));
    // a single string and null are accepted too (S3 policy documents)
    assert_eq!(serde_json::from_str::<StringSet>(r#"["b","a","b"]"#).unwrap(), ss(&["a", "b"]));
    assert_eq!(serde_json::from_str::<StringSet>(r#""solo""#).unwrap(), ss(&["solo"]));
    assert_eq!(serde_json::from_str::<StringSet>("null").unwrap(), new_string_set());
    assert!(serde_json::from_str::<StringSet>("[1]").is_err());
    assert!(serde_json::from_str::<StringSet>("{}").is_err());
    assert!(decoded.unmarshal_json(b"not json").is_err());
    assert_eq!(decoded, ss(&["x", "y"]), "failed decode keeps the old value");
}
