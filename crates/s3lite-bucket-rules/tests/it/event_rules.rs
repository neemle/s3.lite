//! Event rule matching: prefix/suffix patterns, per-pattern target sets, and the event-name keyed rules map.
use super::common::tid;
use s3lite_bucket_rules::internal::event::*;

fn ids(set: &TargetIDSet) -> Vec<String> {
    let mut v: Vec<String> = set.iter().map(s3lite_bucket_rules::internal::event::TargetID::String).collect();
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
        assert_eq!(NewPattern(prefix, suffix), want, "{prefix:?} + {suffix:?}");
    }
}

#[test]
fn rules_collect_targets_per_pattern_and_match_object_names() {
    let mut rules = Rules::new();
    rules.Add("images/*", tid("1", "webhook"));
    rules.Add("images/*", tid("2", "kafka"));
    rules.Add("*.log", tid("3", "nats"));
    assert_eq!(ids(&rules.Match("images/cat.png")), vec!["1:webhook", "2:kafka"]);
    assert_eq!(ids(&rules.Match("images/app.log")), vec!["1:webhook", "2:kafka", "3:nats"]);
    assert_eq!(ids(&rules.Match("docs/readme")), Vec::<String>::new());
    assert!(rules.MatchSimple("a.log") && !rules.MatchSimple("a.txt"));
}

#[test]
fn rules_union_and_difference_are_set_operations_per_pattern() {
    let mut a = Rules::new();
    a.Add("p/*", tid("1", "x"));
    a.Add("p/*", tid("2", "x"));
    let mut b = Rules::new();
    b.Add("p/*", tid("2", "x"));
    b.Add("q/*", tid("3", "x"));
    let union = a.Union(&b);
    assert_eq!(union.len(), 2);
    assert_eq!(ids(&union["p/*"]), vec!["1:x", "2:x"]);
    let diff = a.Difference(&b);
    assert_eq!(diff.len(), 1);
    assert_eq!(ids(&diff["p/*"]), vec!["1:x"]);
    assert!(a.Difference(&a).is_empty(), "patterns whose set becomes empty are dropped");
    assert_eq!(a.Clone(), a);
}

#[test]
fn a_rules_map_expands_abbreviations_and_matches_by_event() {
    let map = NewRulesMap(&[ObjectCreatedAll], "images/*", tid("1", "webhook"));
    assert_eq!(map.len(), 8, "one entry per expanded name");
    assert_eq!(ids(&map.Match(ObjectCreatedPut, "images/a.png")), vec!["1:webhook"]);
    assert_eq!(ids(&map.Match(ObjectCreatedCopy, "images/a.png")), vec!["1:webhook"]);
    assert!(ids(&map.Match(ObjectRemovedDelete, "images/a.png")).is_empty(), "other event family");
    assert!(ids(&map.Match(ObjectCreatedPut, "docs/a.png")).is_empty(), "other pattern");
    assert!(map.MatchSimple(ObjectCreatedPost, "images/x") && !map.MatchSimple(ObjectCreatedPost, "x"));
}

#[test]
fn an_empty_pattern_matches_every_object() {
    let map = NewRulesMap(&[ObjectRemovedDelete], "", tid("1", "webhook"));
    assert!(map.MatchSimple(ObjectRemovedDelete, "any/object/at/all"));
    assert!(map.MatchSimple(ObjectRemovedDelete, ""));
}

#[test]
fn rules_maps_add_and_remove_by_event_and_pattern() {
    let mut all = NewRulesMap(&[ObjectCreatedPut], "a/*", tid("1", "x"));
    all.Add(NewRulesMap(&[ObjectCreatedPut, ObjectRemovedDelete], "a/*", tid("2", "x")));
    assert_eq!(ids(&all.Match(ObjectCreatedPut, "a/k")), vec!["1:x", "2:x"]);
    assert_eq!(ids(&all.Match(ObjectRemovedDelete, "a/k")), vec!["2:x"]);
    all.Remove(&NewRulesMap(&[ObjectCreatedPut, ObjectRemovedDelete], "a/*", tid("2", "x")));
    assert_eq!(ids(&all.Match(ObjectCreatedPut, "a/k")), vec!["1:x"]);
    assert!(!all.contains_key(&ObjectRemovedDelete), "an event without rules disappears");
    let copy = all.Clone();
    all.Remove(&copy);
    assert!(all.is_empty());
}
