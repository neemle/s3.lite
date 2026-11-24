use crate::it_tests::common::*;
use crate::internal::bucket::lifecycle::*;
use crate::internal::bucket::object::lock;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::it_tests::lifecycle_documents::are_validated::{accepted, parse, rule_with};
use crate::it_tests::lifecycle_documents::constants::EXPIRE;

pub(super) fn invalid_top_level_filters() -> Vec<(String, &'static str)> {
    let oversized_key = "k".repeat(129);
    let oversized_value = "v".repeat(257);
    vec![
        (format!("<Filter><Prefix>a</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></Filter>{EXPIRE}"), "exactly one of Prefix, Tag, or And"),
        (format!("<Filter><ObjectSizeLessThan>-5</ObjectSizeLessThan></Filter>{EXPIRE}"), "not well-formed"),
        (format!("<Filter><ObjectSizeGreaterThan>-5</ObjectSizeGreaterThan></Filter>{EXPIRE}"), "not well-formed"),
        (format!("<Filter><Tag><Key>{oversized_key}</Key><Value>v</Value></Tag></Filter>{EXPIRE}"), "TagKey you have provided is invalid"),
        (format!("<Filter><Tag><Key>k</Key><Value>{oversized_value}</Value></Tag></Filter>{EXPIRE}"), "TagValue you have provided is invalid"),
        (format!("<Filter><Bogus/></Filter>{EXPIRE}"), "unknown XML Tag"),
        (format!("<Filter><Tag><Key>k</Key><Bogus>1</Bogus></Tag></Filter>{EXPIRE}"), "unknown XML Tag"),
        (format!("<Filter><Tag><Key>a</Key><Key>b</Key></Tag></Filter>{EXPIRE}"), "duplicated XML Tag"),
        (format!("<Filter><ObjectSizeLessThan>big</ObjectSizeLessThan></Filter>{EXPIRE}"), "invalid digit"),
    ]
}

pub(super) fn invalid_and_filters() -> Vec<(String, &'static str)> {
    vec![
        (format!("<Filter><And><Prefix>p</Prefix></And></Filter>{EXPIRE}"), "not well-formed"),
        (format!("<Filter><And><ObjectSizeGreaterThan>5</ObjectSizeGreaterThan></And></Filter>{EXPIRE}"), "not well-formed"),
        (format!("<Filter><And><ObjectSizeLessThan>5</ObjectSizeLessThan></And></Filter>{EXPIRE}"), "not well-formed"),
        (format!("<Filter><And><Prefix>p</Prefix><Tag><Value>v</Value></Tag></And></Filter>{EXPIRE}"), "TagKey you have provided is invalid"),
    ]
}

pub(super) fn invalid_and_filters_with_tags() -> Vec<(String, &'static str)> {
    let oversized_key = "k".repeat(129);
    vec![
        (
            format!("<Filter><And><Tag><Key>k</Key><Value>1</Value></Tag><Tag><Key>k</Key><Value>2</Value></Tag></And></Filter>{EXPIRE}"),
            "Duplicate Tag Keys",
        ),
        (
            format!("<Filter><And><Prefix>p</Prefix><Tag><Key>{oversized_key}</Key><Value>v</Value></Tag></And></Filter>{EXPIRE}"),
            "TagKey you have provided is invalid",
        ),
        (
            format!("<Filter><And><Prefix>p</Prefix><Tag><Key>k</Key><Value>v</Value></Tag><ObjectSizeLessThan>-1</ObjectSizeLessThan></And></Filter>{EXPIRE}"),
            "not well-formed",
        ),
        (
            format!("<Filter><And><Prefix>p</Prefix><Tag><Key>k</Key><Value>v</Value></Tag><ObjectSizeGreaterThan>-1</ObjectSizeGreaterThan></And></Filter>{EXPIRE}"),
            "not well-formed",
        ),
    ]
}

pub(super) fn valid_filter_documents() -> Vec<String> {
    vec![
        format!("<Filter></Filter>{EXPIRE}"),
        format!("<Filter><ObjectSizeLessThan>10</ObjectSizeLessThan></Filter>{EXPIRE}"),
        format!("<Filter><ObjectSizeGreaterThan>10</ObjectSizeGreaterThan></Filter>{EXPIRE}"),
        format!("<Filter><ObjectSizeGreaterThan></ObjectSizeGreaterThan></Filter>{EXPIRE}"),
        format!("<Filter><Tag><Key></Key><Value>v</Value></Tag></Filter>{EXPIRE}"),
        format!(
            "<Filter><And><Prefix>p</Prefix><ObjectSizeGreaterThan>1</ObjectSizeGreaterThan><ObjectSizeLessThan>9</ObjectSizeLessThan></And></Filter>{EXPIRE}"
        ),
    ]
}

#[test]
fn a_locked_bucket_refuses_delete_marker_expiration_but_not_plain_rules() {
    let locked = lock::Retention { lock_enabled: true, ..Default::default() };
    let marker = parse(&rule_with("<DelMarkerExpiration><Days>3</Days></DelMarkerExpiration>")).expect("parse");
    assert!(marker.ensure_valid(&locked).is_err());
    parse(&rule_with(EXPIRE)).expect("parse").ensure_valid(&locked).expect("a plain expiration is fine on a locked bucket");
}

#[test]
fn the_expiry_update_time_is_read_and_must_be_a_timestamp() {
    let lifecycle = accepted(&format!("{}<ExpiryUpdatedAt>2024-03-05T10:00:00Z</ExpiryUpdatedAt>", rule_with(EXPIRE)));
    assert_eq!(lifecycle.expiry_updated_at, Some(at(2024, 3, 5, 10, 0)));
    assert!(parse(&format!("{}<ExpiryUpdatedAt>soon</ExpiryUpdatedAt>", rule_with(EXPIRE))).is_err());
}

#[test]
fn rules_report_whether_they_are_active_at_a_prefix() {
    let active = [
        "<Expiration><Days>5</Days></Expiration>",
        "<Expiration><Date>2001-01-01T00:00:00Z</Date></Expiration>",
        "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>",
        "<NoncurrentVersionExpiration><NoncurrentDays>5</NoncurrentDays></NoncurrentVersionExpiration>",
        "<NoncurrentVersionExpiration><NewerNoncurrentVersions>5</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
        "<NoncurrentVersionTransition><NoncurrentDays>5</NoncurrentDays><StorageClass>X</StorageClass></NoncurrentVersionTransition>",
        "<DelMarkerExpiration><Days>5</Days></DelMarkerExpiration>",
        "<Transition><Days>0</Days><StorageClass>X</StorageClass></Transition>",
        "<Transition><Date>2001-01-01T00:00:00Z</Date></Transition>",
    ];
    for parts in active {
        let lifecycle = parse(&rule_with(parts)).expect(parts);
        assert!(lifecycle.has_active_rules(""), "{parts}");
    }
    let inactive = [
        "<Expiration><Date>2999-01-01T00:00:00Z</Date></Expiration>",
        "<Expiration><ExpiredObjectDeleteMarker>false</ExpiredObjectDeleteMarker></Expiration>",
        "<Transition><Date>2999-01-01T00:00:00Z</Date></Transition>",
        "",
    ];
    for parts in inactive {
        let lifecycle = parse(&rule_with(parts)).expect(parts);
        assert!(!lifecycle.has_active_rules(""), "{parts}");
    }
}

#[test]
fn a_rule_covers_the_prefixes_that_contain_or_extend_its_own() {
    let lifecycle = accepted(&rule_with(&format!("<Filter><Prefix>logs/app/</Prefix></Filter>{EXPIRE}")));
    assert!(lifecycle.has_active_rules("logs/"), "a prefix above the rule's");
    assert!(lifecycle.has_active_rules("logs/app/2024"), "a prefix below the rule's");
    assert!(!lifecycle.has_active_rules("data/"));
    let everything = accepted(&rule_with(EXPIRE));
    assert!(everything.has_active_rules("anything/"), "a rule without a prefix covers every prefix");
}

#[test]
fn actions_have_names_and_classes() {
    let actions = [
        (NONE_ACTION, "NoneAction", [false, false, false, false]),
        (DELETE_ACTION, "DeleteAction", [false, false, false, true]),
        (DELETE_VERSION_ACTION, "DeleteVersionAction", [false, true, false, true]),
        (TRANSITION_ACTION, "TransitionAction", [false, false, false, false]),
        (TRANSITION_VERSION_ACTION, "TransitionVersionAction", [false, false, false, false]),
        (DELETE_RESTORED_ACTION, "DeleteRestoredAction", [true, false, false, true]),
        (DELETE_RESTORED_VERSION_ACTION, "DeleteRestoredVersionAction", [true, true, false, true]),
        (DELETE_ALL_VERSIONS_ACTION, "DeleteAllVersionsAction", [false, false, true, true]),
        (DEL_MARKER_DELETE_ALL_VERSIONS_ACTION, "DelMarkerDeleteAllVersionsAction", [false, false, true, true]),
        (ACTION_COUNT, "ActionCount", [false, false, false, false]),
    ];
    for (action, name, [restored, versioned, all, any]) in actions {
        assert_eq!(action.string(), name);
        assert_eq!(action.to_string(), name);
        assert_eq!(
            (action.delete_restored(), action.delete_versioned(), action.delete_all(), action.delete()),
            (restored, versioned, all, any),
            "{name}"
        );
    }
    assert_eq!(Action(42).string(), "Action(42)");
    assert_eq!(Action(-1).string(), "Action(-1)");
}

#[test]
fn small_value_types_print_their_text() {
    let lifecycle =
        accepted(&rule_with(&format!("<Prefix>old/</Prefix><Filter><Tag><Key>k</Key><Value>v</Value></Tag></Filter>{EXPIRE}")));
    let rule = &lifecycle.rules[0];
    assert_eq!((rule.prefix.string(), rule.prefix.to_string()), ("old/".to_string(), "old/".to_string()));
    assert_eq!((rule.filter.tag.string(), rule.filter.tag.to_string()), ("k=v".to_string(), "k=v".to_string()));
    assert!(!rule.clone_non_transition().expiration.is_null());
}

#[test]
fn the_error_type_keeps_its_message_when_copied() {
    let error = errorf("boom".to_string());
    let typed = error.downcast_ref::<Error>().expect("lifecycle errors are typed");
    assert_eq!(typed.to_string(), "boom");
    let copy = typed.clone();
    assert_eq!(copy.to_string(), "boom");
    assert!(std::error::Error::source(&copy).is_some_and(|source| source.to_string() == "boom"));
    let empty = Error { err: None };
    assert_eq!(empty.to_string(), "lifecycle: cause <nil>");
    assert!(std::error::Error::source(&empty).is_none());
    assert_eq!(empty.clone().to_string(), "lifecycle: cause <nil>");
}

fn live_object(tags: &str, size: i64) -> ObjectOpts {
    ObjectOpts {
        name: "p/x".into(),
        user_tags: tags.into(),
        size,
        mod_time: at(2020, 1, 1, 0, 0),
        is_latest: true,
        num_versions: 1,
        ..Default::default()
    }
}

#[test]
fn filters_match_object_tags_and_sizes_through_the_rule_selection() {
    let now = at(2024, 1, 1, 0, 0);
    assert_tag_filters_select_objects(now);
    assert_size_filters_select_objects(now);
    assert_single_size_bounds_select_objects(now);
}

fn assert_tag_filters_select_objects(now: Timestamp) {
    let two_tags = format!(
        "<Filter><And><Prefix>p/</Prefix><Tag><Key>a</Key><Value>1</Value></Tag><Tag><Key>b</Key><Value>2</Value></Tag></And></Filter>{EXPIRE}"
    );
    let tagged = accepted(&rule_with(&two_tags));
    assert_eq!(tagged.eval(&live_object("a=1&b=2", 0), now, 0).action, DELETE_ACTION);
    assert_eq!(tagged.eval(&live_object("a=1", 0), now, 0).action, NONE_ACTION, "fewer tags than the filter names");
    assert_eq!(tagged.eval(&live_object("a=1&b=3", 0), now, 0).action, NONE_ACTION, "a tag with another value");
    assert_eq!(tagged.eval(&live_object("", 0), now, 0).action, NONE_ACTION);
}

fn assert_size_filters_select_objects(now: Timestamp) {
    let both_sizes = format!(
        "<Filter><And><Prefix>p/</Prefix><ObjectSizeGreaterThan>100</ObjectSizeGreaterThan><ObjectSizeLessThan>1000</ObjectSizeLessThan></And></Filter>{EXPIRE}"
    );
    let sized = accepted(&rule_with(&both_sizes));
    for (size, want) in [(100, NONE_ACTION), (101, DELETE_ACTION), (999, DELETE_ACTION), (1000, NONE_ACTION)] {
        assert_eq!(sized.eval(&live_object("", size), now, 0).action, want, "size {size}");
    }
    let marker = ObjectOpts { delete_marker: true, ..live_object("", 1) };
    assert_eq!(sized.eval(&marker, now, 0).action, DELETE_VERSION_ACTION, "delete markers are not filtered by size");
}

fn assert_single_size_bounds_select_objects(now: Timestamp) {
    let bigger = accepted(&rule_with(&format!("<Filter><ObjectSizeGreaterThan>100</ObjectSizeGreaterThan></Filter>{EXPIRE}")));
    assert_eq!(bigger.eval(&live_object("", 50), now, 0).action, NONE_ACTION);
    assert_eq!(bigger.eval(&live_object("", 150), now, 0).action, DELETE_ACTION);
    let smaller = accepted(&rule_with(&format!("<Filter><ObjectSizeLessThan>100</ObjectSizeLessThan></Filter>{EXPIRE}")));
    assert_eq!(smaller.eval(&live_object("", 100), now, 0).action, NONE_ACTION);
    assert_eq!(smaller.eval(&live_object("", 99), now, 0).action, DELETE_ACTION);
}

#[test]
fn a_filter_may_carry_its_tags_ready_made() {
    let mut lifecycle = accepted(&rule_with(&format!("<Filter><Prefix>p/</Prefix></Filter>{EXPIRE}")));
    lifecycle.rules[0].filter.cached_tags = Some(HashMap::from([("k".to_string(), "v".to_string())]));
    let now: Timestamp = at(2024, 1, 1, 0, 0);
    assert_eq!(lifecycle.eval(&live_object("k=v", 0), now, 0).action, DELETE_ACTION);
    assert_eq!(lifecycle.eval(&live_object("k=x", 0), now, 0).action, NONE_ACTION);
}

#[test]
fn text_elements_ignore_markup_inside_them() {
    let lifecycle = parse(&format!("<Rule><ID>a<b>c</b>d<!--e-->f</ID><Status>Enabled</Status>{EXPIRE}</Rule>")).expect("parse");
    assert_eq!(lifecycle.rules[0].id, "adf");
}
