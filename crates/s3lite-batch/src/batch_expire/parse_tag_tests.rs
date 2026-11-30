//! The tag string of a version, and the pair matching the expire filters use.
#![warn(unused_must_use)]
use super::*;
use anyhow::Context as _;

#[test]
fn an_empty_tag_string_is_an_empty_map_and_a_broken_one_is_no_map_at_all() {
    assert!(parse_tag_map("").unwrap().is_empty(), "a version without tags has an empty map");
    let map = parse_tag_map("name=pick1&class=secret").unwrap();
    assert_eq!(map.len(), 2);
    assert_eq!(map.get("name").map(String::as_str), Some("pick1"));
    assert!(parse_tag_map("name=pick1&=2").is_none(), "a tag without a key is not a tag set at all");
}

#[test]
fn every_filter_of_a_rule_has_to_find_one_of_the_pairs_of_the_version() {
    let filters = [BatchJobKV { key: "name".to_string(), value: "pick*".to_string(), ..Default::default() }];
    let pairs = [("name".to_string(), "pick1".to_string()), ("class".to_string(), "secret".to_string())];
    assert!(every_filter_matches(&filters, pairs.iter().map(|(key, value)| (key, value))));

    let without = [("class".to_string(), "secret".to_string())];
    assert!(!every_filter_matches(&filters, without.iter().map(|(key, value)| (key, value))), "a version that misses one filter of the rule is not matched");
}

#[test]
fn an_object_lock_refusal_is_seen_through_the_causes_of_an_error() {
    let locked = Error::new(crate::ObjectLocked::default()).context("purging the key");
    assert!(is_err_object_locked(&locked));
    assert!(!is_err_object_locked(&anyhow::anyhow!("the drive went away")));
    assert!(errors_is(&locked, &crate::ObjectLocked::default()));
    assert!(!errors_is(&locked, &"a different message"));
}