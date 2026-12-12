//! The order in which a save to a shared volume writes sub-systems and targets.
use super::stored_form;

#[test]
fn sub_systems_and_targets_are_written_in_sorted_order() {
    let given = br#"{"site":{"b":[],"_":[]},"api":{"_":[{"key":"z","value":""},{"key":"a","value":""}]}}"#.to_vec();

    let stored = stored_form(given, b"{}").unwrap();
    assert_eq!(
        String::from_utf8(stored).unwrap(),
        r#"{"api":{"_":[{"key":"z","value":""},{"key":"a","value":""}]},"site":{"_":[],"b":[]}}"#,
        "the settings of a target keep their order"
    );
}
