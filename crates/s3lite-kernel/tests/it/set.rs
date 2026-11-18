use s3lite_kernel::domain::kernel::set::*;
use std::collections::BTreeSet;

fn ss(v: &[&str]) -> StringSet {
    create_string_set(v.iter().copied())
}

#[test]
fn add_remove_contains_len() {
    let mut s = new_string_set();
    assert!(s.is_blank());
    assert_eq!(s.length(), 0);
    s.add_entry("b");
    s.add_entry(String::from("a"));
    s.add_entry("a"); // duplicate
    assert_eq!(s.length(), 2);
    assert!(s.includes("a") && s.includes("b") && !s.includes("c"));
    assert_eq!(s.to_slice(), vec!["a", "b"], "sorted order");
    s.remove_entries("a");
    s.remove_entries("missing");
    assert_eq!(s.to_slice(), vec!["b"]);
    assert!(!s.is_blank());
}

#[test]
fn set_algebra() {
    let a = ss(&["a", "b", "c"]);
    let b = ss(&["b", "c", "d"]);
    assert_eq!(a.intersection(&b), ss(&["b", "c"]));
    assert_eq!(a.difference(&b), ss(&["a"]));
    assert_eq!(b.difference(&a), ss(&["d"]));
    assert_eq!(a.union(&b), ss(&["a", "b", "c", "d"]));
    assert!(a.equals(ss(&["c", "b", "a"])));
    assert!(!a.equals(&b));
    assert!(a.intersection(new_string_set()).is_blank());
    assert_eq!(a.union(new_string_set()), a);
}

#[test]
fn func_match_and_apply_func() {
    let a = ss(&["foo", "bar", "baz"]);
    let m = a.func_match(|k, pat| k.starts_with(pat), "ba");
    assert_eq!(m, ss(&["bar", "baz"]));
    assert!(a.func_match(|_, _| false, "x").is_blank());
    assert_eq!(a.apply_func(str::to_uppercase), ss(&["FOO", "BAR", "BAZ"]));
    // collisions collapse
    assert_eq!(a.apply_func(|_| "x".to_string()), ss(&["x"]));
}

#[test]
fn clone_copy_and_formatting() {
    let a = ss(&["x", "y"]);
    let mut c = a.duplicate();
    c.add_entry("z");
    assert_eq!(a.length(), 2);
    assert_eq!(c.length(), 3);
    assert_eq!(copy_string_set(&a), a);
    assert_eq!(a.string(), "[\"x\", \"y\"]");
    assert_eq!(format!("{a}"), "[\"x\", \"y\"]");
    assert_eq!(format!("{a:?}"), "[\"x\", \"y\"]");
    let s: Set<u8> = BTreeSet::from([2, 1]);
    assert_eq!(s.len(), 2);
}

#[test]
fn iteration_and_conversions() {
    let a = ss(&["b", "a"]);
    let by_ref: Vec<&String> = (&a).into_iter().collect();
    assert_eq!(by_ref, vec!["a", "b"]);
    let owned: Vec<String> = a.clone().into_iter().collect();
    assert_eq!(owned, vec!["a", "b"]);
    let collected: StringSet = vec!["q".to_string(), "p".to_string()].into_iter().collect();
    assert_eq!(collected.to_slice(), vec!["p", "q"]);
    assert_eq!(StringSet::from(vec!["z".to_string(), "z".to_string()]).length(), 1);
    // Deref gives the BTreeSet API, DerefMut the mutating one
    let mut m = ss(&["k"]);
    assert_eq!(m.iter().count(), 1);
    m.insert("j".to_string());
    assert_eq!(m.first().map(String::as_str), Some("j"));
    assert_eq!(a.as_ref(), &a);
}

#[test]
fn json_roundtrip_and_lenient_decoding() {
    let a = ss(&["b", "a"]);
    assert_eq!(a.marshal_json().unwrap(), br#"["a","b"]"#);
    assert_eq!(serde_json::to_string(&a).unwrap(), r#"["a","b"]"#);
    let mut d = new_string_set();
    d.unmarshal_json(br#"["x","y","x"]"#).unwrap();
    assert_eq!(d, ss(&["x", "y"]));
    // a single string and null are accepted too (S3 policy documents)
    assert_eq!(serde_json::from_str::<StringSet>(r#"["b","a","b"]"#).unwrap(), ss(&["a", "b"]));
    assert_eq!(serde_json::from_str::<StringSet>(r#""solo""#).unwrap(), ss(&["solo"]));
    assert_eq!(serde_json::from_str::<StringSet>("null").unwrap(), new_string_set());
    assert!(serde_json::from_str::<StringSet>("[1]").is_err());
    assert!(serde_json::from_str::<StringSet>("{}").is_err());
    assert!(d.unmarshal_json(b"not json").is_err());
    assert_eq!(d, ss(&["x", "y"]), "failed decode keeps the old value");
}
