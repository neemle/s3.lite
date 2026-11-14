use s3lite_kernel::domain::kernel::set::*;
use std::collections::BTreeSet;

fn ss(v: &[&str]) -> StringSet {
    CreateStringSet(v.iter().copied())
}

#[test]
fn add_remove_contains_len() {
    let mut s = NewStringSet();
    assert!(s.IsEmpty());
    assert_eq!(s.Len(), 0);
    s.Add("b");
    s.Add(String::from("a"));
    s.Add("a"); // duplicate
    assert_eq!(s.Len(), 2);
    assert!(s.Contains("a") && s.Contains("b") && !s.Contains("c"));
    assert_eq!(s.ToSlice(), vec!["a", "b"], "sorted order");
    s.Remove("a");
    s.Remove("missing");
    assert_eq!(s.ToSlice(), vec!["b"]);
    assert!(!s.IsEmpty());
}

#[test]
fn set_algebra() {
    let a = ss(&["a", "b", "c"]);
    let b = ss(&["b", "c", "d"]);
    assert_eq!(a.Intersection(&b), ss(&["b", "c"]));
    assert_eq!(a.Difference(&b), ss(&["a"]));
    assert_eq!(b.Difference(&a), ss(&["d"]));
    assert_eq!(a.Union(&b), ss(&["a", "b", "c", "d"]));
    assert!(a.Equals(ss(&["c", "b", "a"])));
    assert!(!a.Equals(&b));
    assert!(a.Intersection(NewStringSet()).IsEmpty());
    assert_eq!(a.Union(NewStringSet()), a);
}

#[test]
fn func_match_and_apply_func() {
    let a = ss(&["foo", "bar", "baz"]);
    let m = a.FuncMatch(|k, pat| k.starts_with(pat), "ba");
    assert_eq!(m, ss(&["bar", "baz"]));
    assert!(a.FuncMatch(|_, _| false, "x").IsEmpty());
    assert_eq!(a.ApplyFunc(|k| k.to_uppercase()), ss(&["FOO", "BAR", "BAZ"]));
    // collisions collapse
    assert_eq!(a.ApplyFunc(|_| "x".to_string()), ss(&["x"]));
}

#[test]
fn clone_copy_and_formatting() {
    let a = ss(&["x", "y"]);
    let mut c = a.Clone();
    c.Add("z");
    assert_eq!(a.Len(), 2);
    assert_eq!(c.Len(), 3);
    assert_eq!(CopyStringSet(&a), a);
    assert_eq!(a.String(), "[\"x\", \"y\"]");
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
    assert_eq!(collected.ToSlice(), vec!["p", "q"]);
    assert_eq!(StringSet::from(vec!["z".to_string(), "z".to_string()]).Len(), 1);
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
    assert_eq!(a.MarshalJSON().unwrap(), br#"["a","b"]"#);
    assert_eq!(serde_json::to_string(&a).unwrap(), r#"["a","b"]"#);
    let mut d = NewStringSet();
    d.UnmarshalJSON(br#"["x","y","x"]"#).unwrap();
    assert_eq!(d, ss(&["x", "y"]));
    // a single string and null are accepted too (S3 policy documents)
    assert_eq!(serde_json::from_str::<StringSet>(r#"["b","a","b"]"#).unwrap(), ss(&["a", "b"]));
    assert_eq!(serde_json::from_str::<StringSet>(r#""solo""#).unwrap(), ss(&["solo"]));
    assert_eq!(serde_json::from_str::<StringSet>("null").unwrap(), NewStringSet());
    assert!(serde_json::from_str::<StringSet>("[1]").is_err());
    assert!(serde_json::from_str::<StringSet>("{}").is_err());
    assert!(d.UnmarshalJSON(b"not json").is_err());
    assert_eq!(d, ss(&["x", "y"]), "failed decode keeps the old value");
}
