use s3lite_urlkit::{parse_query, parse_query_partial, Values};
use std::collections::HashMap;

#[test]
fn values_get_set_and_add() {
    let mut values = Values::new();
    assert_eq!(values.get_value("a"), "");
    values.add_entry("a", "1");
    values.add_entry("a", "2");
    assert_eq!(values.get_value("a"), "1");
    assert_eq!(values["a"], ["1", "2"]);
    values.set("a", "3");
    assert_eq!(values["a"], ["3"]);
    assert!(values.contains_key("a"));
    values.remove("a");
    assert!(values.is_empty());
}

#[test]
fn values_are_a_map_underneath() {
    let map = HashMap::from([("k".to_string(), vec!["v".to_string()])]);
    let values = Values::from(&map);
    assert_eq!(values.0, map);
    assert_eq!(values.clone(), values);
    assert_ne!(values, Values::default());
    assert!(format!("{values:?}").contains("\"k\""));
}

#[test]
fn encode_is_sorted_and_s3_escaped() {
    let mut values = Values::new();
    values.add_entry("z", "1");
    values.add_entry("a b", "x*y");
    values.add_entry("a b", "2");
    assert_eq!(values.encode_value(), "a+b=x%2Ay&a+b=2&z=1");
    assert_eq!(Values::new().encode_value(), "");
}

#[test]
fn parse_query_keeps_every_value_of_a_key() {
    let values = parse_query("a=1&a=2&b&c=%20+x&&").unwrap();
    assert_eq!(values["a"], ["1", "2"]);
    assert_eq!(values["b"], [""]);
    assert_eq!(values["c"], ["  x"]);
    assert_eq!(values.len(), 3);
    assert!(parse_query("").unwrap().is_empty());
}

#[test]
fn parse_query_fails_on_the_first_bad_pair() {
    assert_eq!(parse_query("a=1&b;c=2").unwrap_err().to_string(), "invalid semicolon separator in query");
    assert_eq!(parse_query("%zz=1").unwrap_err().to_string(), "invalid URL escape \"%zz\"");
    assert_eq!(parse_query("a=%g1&b;").unwrap_err().to_string(), "invalid URL escape \"%g1\"");
}

#[test]
fn parse_query_partial_skips_bad_pairs_and_reports_the_first_error() {
    let (values, error) = parse_query_partial("a=1&b=%zz&c=3;d&e&f=4");
    assert_eq!(values.len(), 3);
    assert_eq!((values.get_value("a"), values.get_value("f")), ("1".to_string(), "4".to_string()));
    assert!(values.contains_key("e"));
    assert_eq!(error.unwrap().to_string(), "invalid URL escape \"%zz\"");
    assert!(parse_query_partial("x=1").1.is_none());
}
