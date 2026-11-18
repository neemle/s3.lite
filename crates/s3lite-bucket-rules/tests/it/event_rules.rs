//! Event rule matching: prefix/suffix patterns, per-pattern target sets, and the event-name keyed rules map.
use super::common::tid;
use s3lite_bucket_rules::internal::event::*;

fn ids(set: &TargetIDSet) -> Vec<String> {
    let mut v: Vec<String> = set.iter().map(s3lite_bucket_rules::internal::event::TargetID::string).collect();
    v.sort();
    v
}

#[test]
fn patterns_join_prefix_and_suffix_with_one_wildcard_each() {
    let rows = [
        ("", "", ""),
        ("images/", "", "images/*"),
        ("images/*", "", "images/*"),
        ("", ".jpg", "*.jpg"),
        ("", "*.jpg", "*.jpg"),
        ("images/", ".jpg", "images/*.jpg"),
        ("images/*", "*.jpg", "images/*.jpg"),
    ];
    for (prefix, suffix, want) in rows {
        assert_eq!(new_pattern(prefix, suffix), want, "{prefix:?} + {suffix:?}");
    }
}

#[test]
fn rules_collect_targets_per_pattern_and_match_object_names() {
    let mut rules = Rules::new();
    rules.add_entry("images/*", tid("1", "webhook"));
    rules.add_entry("images/*", tid("2", "kafka"));
    rules.add_entry("*.log", tid("3", "nats"));
    assert_eq!(ids(&rules.match_("images/cat.png")), vec!["1:webhook", "2:kafka"]);
    assert_eq!(ids(&rules.match_("images/app.log")), vec!["1:webhook", "2:kafka", "3:nats"]);
    assert_eq!(ids(&rules.match_("docs/readme")), Vec::<String>::new());
    assert!(rules.match_simple("a.log") && !rules.match_simple("a.txt"));
}

#[test]
fn rules_union_and_difference_are_set_operations_per_pattern() {
    let mut a = Rules::new();
    a.add_entry("p/*", tid("1", "x"));
    a.add_entry("p/*", tid("2", "x"));
    let mut b = Rules::new();
    b.add_entry("p/*", tid("2", "x"));
    b.add_entry("q/*", tid("3", "x"));
    let union = a.union(&b);
    assert_eq!(union.len(), 2);
    assert_eq!(ids(&union["p/*"]), vec!["1:x", "2:x"]);
    let diff = a.difference(&b);
    assert_eq!(diff.len(), 1);
    assert_eq!(ids(&diff["p/*"]), vec!["1:x"]);
    assert!(a.difference(&a).is_empty(), "patterns whose set becomes empty are dropped");
    assert_eq!(a.duplicate(), a);
}

#[test]
fn a_rules_map_expands_abbreviations_and_matches_by_event() {
    let map = new_rules_map(&[OBJECT_CREATED_ALL], "images/*", tid("1", "webhook"));
    assert_eq!(map.len(), 8, "one entry per expanded name");
    assert_eq!(ids(&map.match_(OBJECT_CREATED_PUT, "images/a.png")), vec!["1:webhook"]);
    assert_eq!(ids(&map.match_(OBJECT_CREATED_COPY, "images/a.png")), vec!["1:webhook"]);
    assert!(ids(&map.match_(OBJECT_REMOVED_DELETE, "images/a.png")).is_empty(), "other event family");
    assert!(ids(&map.match_(OBJECT_CREATED_PUT, "docs/a.png")).is_empty(), "other pattern");
    assert!(map.match_simple(OBJECT_CREATED_POST, "images/x") && !map.match_simple(OBJECT_CREATED_POST, "x"));
}

#[test]
fn an_empty_pattern_matches_every_object() {
    let map = new_rules_map(&[OBJECT_REMOVED_DELETE], "", tid("1", "webhook"));
    assert!(map.match_simple(OBJECT_REMOVED_DELETE, "any/object/at/all"));
    assert!(map.match_simple(OBJECT_REMOVED_DELETE, ""));
}

#[test]
fn rules_maps_add_and_remove_by_event_and_pattern() {
    let mut all = new_rules_map(&[OBJECT_CREATED_PUT], "a/*", tid("1", "x"));
    all.add_entry(new_rules_map(&[OBJECT_CREATED_PUT, OBJECT_REMOVED_DELETE], "a/*", tid("2", "x")));
    assert_eq!(ids(&all.match_(OBJECT_CREATED_PUT, "a/k")), vec!["1:x", "2:x"]);
    assert_eq!(ids(&all.match_(OBJECT_REMOVED_DELETE, "a/k")), vec!["2:x"]);
    all.remove_entries(&new_rules_map(&[OBJECT_CREATED_PUT, OBJECT_REMOVED_DELETE], "a/*", tid("2", "x")));
    assert_eq!(ids(&all.match_(OBJECT_CREATED_PUT, "a/k")), vec!["1:x"]);
    assert!(!all.contains_key(&OBJECT_REMOVED_DELETE), "an event without rules disappears");
    let copy = all.duplicate();
    all.remove_entries(&copy);
    assert!(all.is_empty());
}
