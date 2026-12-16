//! String sets: the operations of two sets and the forms one is read from.
use s3lite_s3client::set::{StringSet, create_string_set, new_string_set};

fn set(items: &[&str]) -> StringSet {
    create_string_set(items.iter().copied())
}

#[test]
fn entries_are_added_and_removed() {
    let mut names = new_string_set();
    assert!(names.is_blank());
    names.add_entry("b");
    names.add_entry("a");
    names.remove_entries("none");
    assert_eq!(
        (names.length(), names.to_slice()),
        (2, vec!["a".to_string(), "b".to_string()])
    );
    names.remove_entries("a");
    assert_eq!((names.includes("a"), names.includes("b")), (false, true));
}

#[test]
fn two_sets_are_combined() {
    let (left, right) = (set(&["a", "b"]), set(&["b", "c"]));
    assert!(left.intersection(&right).equals(set(&["b"])));
    assert!(left.difference(&right).equals(set(&["a"])));
    assert!(left.union(&right).equals(set(&["a", "b", "c"])));
}

#[test]
fn a_set_is_filtered_and_mapped() {
    let names = set(&["app", "apple", "pear"]);
    let matched = names.func_match(|name, start| name.starts_with(start), "app");
    assert_eq!(matched, set(&["app", "apple"]));
    let upper = names.apply_func(|name| name.to_uppercase());
    assert_eq!(upper, set(&["APP", "APPLE", "PEAR"]));
}

#[test]
fn a_set_is_read_from_a_text_a_list_or_nothing() {
    let read = |json: &str| serde_json::from_str::<StringSet>(json);
    assert_eq!(read("\"one\"").expect("a text"), set(&["one"]));
    assert_eq!(read("[\"b\",\"a\",\"b\"]").expect("a list"), set(&["a", "b"]));
    assert!(read("null").expect("nothing").is_blank());
    assert!(read("7").is_err());
    let owned: StringSet = serde_json::from_value(serde_json::json!("owned")).expect("a text");
    assert_eq!(serde_json::to_string(&owned).expect("written"), "[\"owned\"]");
}
