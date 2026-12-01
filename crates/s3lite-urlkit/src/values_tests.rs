//! Unit tests of the query multimap and of the strict parser: what a caller sees for a key that is not there,
//! how the values go back on the wire, and which malformed pairs stop the parse.

use super::{Values, parse_pair, parse_query, parse_query_partial};
use std::collections::HashMap;

#[test]
fn a_missing_key_and_a_key_without_values_answer_the_empty_text() {
    let mut values = Values::new();
    assert_eq!(values.get_value("a"), "");
    values.0.insert("empty".to_string(), Vec::new());
    assert_eq!(values.get_value("empty"), "");
    values.add_entry("k", "1");
    values.add_entry("k", "2");
    assert_eq!(values.get_value("k"), "1");
    assert_eq!(values["k"], ["1", "2"]);
    assert_eq!(values.get_value(&"k".to_string()), "1");
}

#[test]
fn set_replaces_what_add_appends_to() {
    let mut values = Values::new();
    values.add_entry("a", "1");
    values.set("a", "3");
    assert_eq!(values["a"], ["3"]);
    values.add_entry("b", "x");
    assert_eq!(values.get_value("b"), "x");
    values.remove("b");
    assert!(!values.contains_key("b"));
    assert_eq!(values.len(), 1);
}

#[test]
fn the_multimap_is_a_plain_map_underneath() {
    let map = HashMap::from([("k".to_string(), vec!["v".to_string()])]);
    let values = Values::from(&map);
    assert_eq!(values.0, map);
    assert_eq!(values.clone(), values);
    assert_ne!(values, Values::default());
    assert!(format!("{values:?}").contains("\"k\""));
    assert_eq!(values.len(), 1);
}

#[test]
fn encode_sorts_by_key_and_escapes_both_sides() {
    let mut values = Values::new();
    values.add_entry("z", "1");
    values.add_entry("a b", "x*y");
    values.add_entry("a b", "2");
    assert_eq!(values.encode_value(), "a+b=x%2Ay&a+b=2&z=1");
    assert_eq!(Values::new().encode_value(), "");
    let mut empty_value = Values::new();
    empty_value.add_entry("k", "");
    assert_eq!(empty_value.encode_value(), "k=");
}

#[test]
fn a_pair_is_a_key_and_a_value_or_a_semicolon_error() {
    assert_eq!(parse_pair("a=1"), Ok(("a".to_string(), "1".to_string())));
    assert_eq!(parse_pair("flag"), Ok(("flag".to_string(), String::new())));
    assert_eq!(parse_pair("=1"), Ok((String::new(), "1".to_string())));
    assert_eq!(parse_pair("a+b=c+d"), Ok(("a b".to_string(), "c d".to_string())));
    assert_eq!(parse_pair("a%2Fb=%7E"), Ok(("a/b".to_string(), "~".to_string())));
    assert_eq!(parse_pair("a;b"), Err("invalid semicolon separator in query".to_string()));
    assert_eq!(parse_pair("%zz=1"), Err("invalid URL escape \"%zz\"".to_string()));
    assert_eq!(parse_pair("a=%zz"), Err("invalid URL escape \"%zz\"".to_string()));
}

#[test]
fn a_partial_parse_keeps_the_good_pairs_and_reports_the_first_error() {
    let (values, error) = parse_query_partial("a=1&b=%zz&c=3;d&e&f=4");
    assert_eq!(values.len(), 3);
    assert_eq!(values.get_value("a"), "1");
    assert!(!values.contains_key("c"));
    assert_eq!(values.get_value("f"), "4");
    assert!(values.contains_key("e"));
    assert_eq!(error.unwrap().to_string(), "invalid URL escape \"%zz\"");
    assert!(parse_query_partial("x=1").1.is_none());
    assert!(parse_query_partial("").0.is_empty());
    assert!(parse_query_partial("&&").0.is_empty());
    assert_eq!(parse_query_partial("a=1&b;").1.unwrap().to_string(), "invalid semicolon separator in query");
    assert_eq!(parse_query_partial("%zz&%yy").1.unwrap().to_string(), "invalid URL escape \"%zz\"");
}

#[test]
fn the_strict_parse_stops_at_the_first_bad_pair() {
    let values = parse_query("a=1&a=2&b&c=%20+x&&").unwrap();
    assert_eq!(values["a"], ["1", "2"]);
    assert_eq!(values["b"], [""]);
    assert_eq!(values["c"], ["  x"]);
    assert_eq!(values.len(), 3);
    assert!(parse_query("").unwrap().is_empty());
    assert_eq!(parse_query("a=1&b;c=2").unwrap_err().to_string(), "invalid semicolon separator in query");
    assert_eq!(parse_query("%zz=1").unwrap_err().to_string(), "invalid URL escape \"%zz\"");
    assert_eq!(parse_query("a=%g1&b;").unwrap_err().to_string(), "invalid URL escape \"%g1\"");
}
