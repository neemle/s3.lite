//! `pkg::set::StringSet`: construction from every accepted input, set algebra, matching, JSON.
use s3lite_s3client::set::*;
use std::collections::{BTreeSet, HashSet};

fn s(v: &[&str]) -> StringSet {
    CreateStringSet(v.to_vec())
}

#[test]
fn create_from_every_input_shape() {
    let owned: Vec<String> = vec!["b".into(), "a".into(), "a".into()];
    let expect = s(&["a", "b"]);
    assert_eq!(CreateStringSet(owned.clone()), expect);
    assert_eq!(CreateStringSet(&owned), expect);
    assert_eq!(CreateStringSet(&owned[..]), expect);
    assert_eq!(CreateStringSet(vec!["b", "a"]), expect);
    assert_eq!(CreateStringSet(&vec!["b", "a"]), expect);
    assert_eq!(CreateStringSet(&["b", "a"][..]), expect);
    assert_eq!(CreateStringSet(["b", "a"]), expect);
    assert_eq!(CreateStringSet(&["b", "a"]), expect);
    assert_eq!(CreateStringSet(["b".to_string(), "a".to_string()]), expect);
    assert_eq!(CreateStringSet(&["b".to_string(), "a".to_string()]), expect);
    let (a, b) = ("a".to_string(), "b".to_string());
    assert_eq!(CreateStringSet(vec![&a, &b]), expect);
    assert_eq!(CreateStringSet(&[&a, &b][..]), expect);
    assert_eq!(CreateStringSet("a"), s(&["a"]));
    assert_eq!(CreateStringSet("a".to_string()), s(&["a"]));
    assert_eq!(CreateStringSet(&a), s(&["a"]));
    let hs: HashSet<String> = ["a".to_string(), "b".to_string()].into_iter().collect();
    assert_eq!(CreateStringSet(&hs), expect);
    assert_eq!(CreateStringSet(hs), expect);
    let bs: BTreeSet<String> = ["a".to_string(), "b".to_string()].into_iter().collect();
    assert_eq!(CreateStringSet(&bs), expect);
    assert_eq!(CreateStringSet(bs), expect);
    assert_eq!(CreateStringSet(&expect), expect);
    assert_eq!(CreateStringSet(expect.clone()), expect);
    assert!(NewStringSet().IsEmpty());
    assert_eq!(CopyStringSet(&expect), expect);
    assert_eq!(expect.Clone(), expect);
}

#[test]
fn basic_operations() {
    let mut set = NewStringSet();
    set.Add("x");
    set.Add(String::from("y"));
    assert_eq!(set.Len(), 2);
    assert!(set.Contains("x") && set.Contains(String::from("y")) && !set.Contains("z"));
    set.Remove("x");
    set.Remove("missing");
    assert_eq!(set.ToSlice(), vec!["y".to_string()]);
    assert_eq!(set.String(), "[y]");
    assert_eq!(format!("{}", s(&["b", "a"])), "[a b]");
    assert_eq!(set.len(), 1, "deref to the BTreeSet");
    set.insert("q".into());
    assert_eq!(set.iter().count(), 2);
}

#[test]
fn set_algebra() {
    let a = s(&["1", "2", "3"]);
    let b = s(&["3", "4"]);
    assert_eq!(a.Intersection(&b), s(&["3"]));
    assert_eq!(a.Difference(&b), s(&["1", "2"]));
    assert_eq!(a.Union(&b), s(&["1", "2", "3", "4"]));
    assert!(s(&["3"]).SubsetOf(&b));
    assert!(!a.SubsetOf(&b));
    assert!(a.Equals(&a.clone()));
    assert!(!a.Equals(&b));
}

#[test]
fn matching_and_mapping() {
    let set = s(&["abc", "abd", "xyz", "a"]);
    assert_eq!(set.PrefixMatch("ab"), s(&["abc", "abd"]));
    assert_eq!(set.Match("ab?"), s(&["abc", "abd"]));
    assert_eq!(set.Match("*z"), s(&["xyz"]));
    assert_eq!(set.Match("a*"), s(&["a", "abc", "abd"]));
    assert_eq!(set.Match("*b*"), s(&["abc", "abd"]));
    assert_eq!(set.Match("nomatch"), NewStringSet());
    assert_eq!(set.Match("a**"), s(&["a", "abc", "abd"]));
    assert_eq!(set.FuncMatch(|e, m| e.len() == m.len(), "xx"), NewStringSet());
    assert_eq!(set.ApplyFunc(|e| e.to_uppercase()), s(&["ABC", "ABD", "XYZ", "A"]));
}

#[test]
fn json_round_trip_and_leniency() {
    let set = s(&["b", "a"]);
    assert_eq!(set.MarshalJSON().unwrap(), br#"["a","b"]"#);
    assert_eq!(serde_json::to_string(&set).unwrap(), r#"["a","b"]"#);
    let mut got = NewStringSet();
    got.UnmarshalJSON(br#"["a","b"]"#).unwrap();
    assert_eq!(got, set);
    got.UnmarshalJSON(br#""solo""#).unwrap();
    assert_eq!(got, s(&["solo"]));
    got.UnmarshalJSON(b"null").unwrap();
    assert!(got.IsEmpty());
    assert!(got.UnmarshalJSON(b"[1]").is_err());
    assert!(got.UnmarshalJSON(b"7").is_err());
    assert!(got.UnmarshalJSON(b"{").is_err());
    // serde Deserialize accepts the same shapes
    assert_eq!(serde_json::from_str::<StringSet>(r#""solo""#).unwrap(), s(&["solo"]));
    assert_eq!(serde_json::from_str::<StringSet>(r#"["a","b"]"#).unwrap(), set);
    assert_eq!(serde_json::from_str::<StringSet>("null").unwrap(), NewStringSet());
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
