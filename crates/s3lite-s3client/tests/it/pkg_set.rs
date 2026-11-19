//! `pkg::set::StringSet`: construction from every accepted input, set algebra, matching, JSON.
use s3lite_s3client::set::*;

fn s(texts: &[&str]) -> StringSet {
    create_string_set(texts.to_vec())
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
fn iteration_and_collection() {
    let set = s(&["b", "a"]);
    let by_ref: Vec<&String> = (&set).into_iter().collect();
    assert_eq!(by_ref, vec!["a", "b"]);
    let owned: Vec<String> = set.clone().into_iter().collect();
    assert_eq!(owned, vec!["a", "b"]);
    assert_eq!(["a", "b"].into_iter().collect::<StringSet>(), set);
    assert_eq!(vec!["a".to_string(), "b".to_string()].into_iter().collect::<StringSet>(), set);
}
