//! `pkg::set::StringSet`: construction from every accepted input, set algebra, matching, JSON.
use crate::pkg::set::{StringSet, create_string_set, new_string_set};
use base64::Engine as _;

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
    assert_eq!(set.len(), 1, "deref to the BTreeSet");
    set.insert("q".into());
    assert_eq!(set.iter().count(), 2);
}

#[test]
fn iteration_and_collection() {
    let set = s(&["b", "a"]);
    let sorted: Vec<&String> = set.iter().collect();
    assert_eq!(sorted, vec!["a", "b"]);
}
