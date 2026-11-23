//! Lifecycle documents: every token kind the decoder sees, the validation of each element and the XML written back.
use crate::common::{at, s3_doc};
use anyhow::anyhow;
use s3lite_bucket_rules::internal::bucket::lifecycle::{
    ACTION_COUNT, Action, DELETE_ACTION, DELETE_ALL_VERSIONS_ACTION, DELETE_RESTORED_ACTION,
    DELETE_RESTORED_VERSION_ACTION, DELETE_VERSION_ACTION, DEL_MARKER_DELETE_ALL_VERSIONS_ACTION,
    Error, ExpirationDays, Filter, Lifecycle, NONE_ACTION, NoncurrentVersionExpiration, ObjectOpts,
    TRANSITION_ACTION, TRANSITION_VERSION_ACTION, error, errorf, expiration, lifecycle,
    parse_lifecycle_config, parse_lifecycle_config_with_id, rule, transition,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_time::Timestamp;
use std::collections::HashMap;

fn rule_with(parts: &str) -> String {
    format!("<Rule><ID>r</ID><Status>Enabled</Status>{parts}</Rule>")
}

fn parse(rules: &str) -> anyhow::Result<Lifecycle> {
    parse_lifecycle_config(s3_doc("LifecycleConfiguration", rules).as_bytes())
}

fn check(rules: &str) -> anyhow::Result<Lifecycle> {
    let lifecycle = parse(rules)?;
    lifecycle.ensure_valid(&lock::Retention::default())?;
    Ok(lifecycle)
}

/// Asserts that the document is refused, while parsing or while validating, with a message containing `needle`.
fn refused(rules: &str, needle: &str) {
    let error = check(rules).expect_err(rules);
    assert!(error.to_string().contains(needle), "{rules}: {error}");
}

fn accepted(rules: &str) -> Lifecycle {
    check(rules).unwrap_or_else(|error| panic!("{rules}: {error}"))
}

const EXPIRE: &str = "<Expiration><Days>5</Days></Expiration>";

#[test]
fn every_token_kind_of_a_document_is_understood() {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE note><!-- header --><LifecycleConfiguration xmlns=\"x\">\
         <!-- inside --><?pi data?><Rule><ID>x<![CDATA[<y>]]>&amp;&#65;</ID><Status>Enabled</Status>\
         <Filter><Prefix/></Filter>{EXPIRE}</Rule></LifecycleConfiguration>"
    );
    let lifecycle = parse_lifecycle_config(document.as_bytes()).expect("a well-formed document");
    assert_eq!(lifecycle.rules[0].id, "x<y>&A");
    assert!(lifecycle.rules[0].filter.prefix.set);
    lifecycle.ensure_valid(&lock::Retention::default()).expect("valid");
}

#[test]
fn syntax_errors_are_reported_with_their_cause() {
    let cases: [(&str, &str); 8] = [
        ("", "EOF"),
        ("<?xml version=\"1.0\"?>", "EOF"),
        ("<LifecycleConfiguration><Rule><ID>x</ID></Rule>", "unexpected EOF"),
        ("<LifecycleConfiguration>&bogus;</LifecycleConfiguration>", "XML syntax error"),
        ("&bogus;", "XML syntax error"),
        ("<a></b>", "XML syntax error"),
        ("<Foo/>", "expected element type <LifecycleConfiguration>/<BucketLifecycleConfiguration> but have <Foo>"),
        ("<LifecycleConfiguration><Bogus/></LifecycleConfiguration>", "expected element type <Rule> but have <Bogus>"),
    ];
    for (document, needle) in cases {
        let error = parse_lifecycle_config(document.as_bytes()).expect_err(document);
        assert!(error.to_string().contains(needle), "{document:?}: {error}");
    }
}

#[test]
fn unknown_elements_inside_known_ones_are_skipped() {
    let lifecycle = accepted(
        "<Rule><ID>r</ID><Status>Enabled</Status><Bogus>1</Bogus>\
         <Filter><And><Prefix>p</Prefix><Tag><Key>k</Key><Value>v</Value></Tag><Bogus/></And></Filter>\
         <Expiration><Days>5</Days><Bogus>1</Bogus></Expiration>\
         <Transition><Days>3</Days><StorageClass>COLD</StorageClass><Bogus/></Transition>\
         <NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays><Bogus/></NoncurrentVersionExpiration>\
         <NoncurrentVersionTransition><NoncurrentDays>2</NoncurrentDays><StorageClass>COLD</StorageClass><Bogus/>\
         </NoncurrentVersionTransition></Rule>\
         <Rule><ID>marker</ID><Status>Enabled</Status><DelMarkerExpiration><Days>4</Days><Bogus/></DelMarkerExpiration></Rule>",
    );
    assert_eq!(lifecycle.rules.len(), 2);
    assert_eq!(lifecycle.rules[1].del_marker_expiration.days, 4);
}

const ALL_ELEMENTS_DOCUMENT: &str = "<Rule><ID>a</ID><Filter><And><Prefix>p/</Prefix><ObjectSizeGreaterThan>100</ObjectSizeGreaterThan>\
     <ObjectSizeLessThan>1000</ObjectSizeLessThan></And></Filter><Status>Enabled</Status>\
     <Expiration><Days>5</Days></Expiration><Transition><Days>3</Days><StorageClass>COLD</StorageClass></Transition>\
     <NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays><NewerNoncurrentVersions>4</NewerNoncurrentVersions>\
     </NoncurrentVersionExpiration><NoncurrentVersionTransition><NoncurrentDays>7</NoncurrentDays>\
     <StorageClass>ARCH</StorageClass></NoncurrentVersionTransition></Rule>\
     <Rule><ID>b</ID><Filter><Tag><Key>k</Key><Value>v</Value></Tag></Filter><Status>Enabled</Status>\
     <Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>\
     <Transition><Date>2030-01-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition></Rule>\
     <Rule><ID>c</ID><Filter><ObjectSizeLessThan>500</ObjectSizeLessThan></Filter><Status>Enabled</Status>\
     <Expiration><Date>2030-06-01T00:00:00Z</Date></Expiration></Rule>\
     <Rule><ID>d</ID><Prefix>old/</Prefix><Status>Enabled</Status><DelMarkerExpiration><Days>9</Days></DelMarkerExpiration></Rule>\
     <Rule><Status>Enabled</Status><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule>\
     <ExpiryUpdatedAt>2024-03-05T10:00:00Z</ExpiryUpdatedAt>";

const MARSHALLED_PARTS: [&str; 12] = [
    "<And><ObjectSizeGreaterThan>100</ObjectSizeGreaterThan><ObjectSizeLessThan>1000</ObjectSizeLessThan><Prefix>p/</Prefix></And>",
    "<Tag><Key>k</Key><Value>v</Value></Tag>",
    "<NoncurrentDays>2</NoncurrentDays><NewerNoncurrentVersions>4</NewerNoncurrentVersions>",
    "<NoncurrentVersionTransition><NoncurrentDays>7</NoncurrentDays><StorageClass>ARCH</StorageClass>",
    "<ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker>",
    "<Transition><Date>2030-01-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition>",
    "<Filter><ObjectSizeLessThan>500</ObjectSizeLessThan></Filter>",
    "<Date>2030-06-01T00:00:00Z</Date>",
    "<DelMarkerExpiration><Days>9</Days></DelMarkerExpiration>",
    "<Prefix>old/</Prefix>",
    "<ExpiredObjectAllVersions>true</ExpiredObjectAllVersions>",
    "<ExpiryUpdatedAt>2024-03-05T10:00:00Z</ExpiryUpdatedAt>",
];

#[test]
fn marshalling_writes_every_element_back() {
    let lifecycle = accepted(ALL_ELEMENTS_DOCUMENT);
    assert_eq!(lifecycle.expiry_updated_at, Some(at(2024, 3, 5, 10, 0)));
    let bytes = lifecycle.marshal_xml_bytes().expect("marshal");
    let text = String::from_utf8(bytes.clone()).expect("utf-8");
    for part in MARSHALLED_PARTS {
        assert!(text.contains(part), "{part} in {text}");
    }
    let again = Lifecycle::unmarshal_xml_bytes(&bytes).expect("what was written reads back");
    assert_eq!(again.marshal_xml_bytes().expect("marshal"), bytes, "serialization is a fixed point");
}

#[test]
fn xml_special_characters_are_escaped_when_written() {
    let lifecycle = accepted(&format!(
        "<Rule><ID>a&amp;b&lt;c&gt;d&#34;e&#39;f&#9;g&#10;h&#13;i</ID><Status>Enabled</Status>{EXPIRE}</Rule>"
    ));
    assert_eq!(lifecycle.rules[0].id, "a&b<c>d\"e'f\tg\nh\ri");
    let text = String::from_utf8(lifecycle.marshal_xml_bytes().expect("marshal")).expect("utf-8");
    assert!(text.contains("<ID>a&amp;b&lt;c&gt;d&#34;e&#39;f&#x9;g&#xA;h&#xD;i</ID>"), "{text}");
}

const EXPIRATION_REFUSALS: [(&str, &str); 15] = [
    ("<Expiration><Days>1</Days><Date>2030-01-01T00:00:00Z</Date></Expiration>", "Exactly one of Days"),
    ("<Expiration><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>", "ExpiredObjectAllVersions"),
    ("<Expiration><Days>1</Days><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>", "Delete marker"),
    (
        "<Expiration><Date>2030-01-01T00:00:00Z</Date><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>",
        "Delete marker",
    ),
    ("<Expiration></Expiration>", "not well-formed"),
    ("<Expiration><Date>junk</Date></Expiration>", "ISO 8601"),
    ("<Expiration><Date>2030-01-01T01:00:00Z</Date></Expiration>", "midnight"),
    ("<Expiration><Date>2030-01-01T00:30:00Z</Date></Expiration>", "midnight"),
    ("<Expiration><Date>2030-01-01T00:00:30Z</Date></Expiration>", "midnight"),
    ("<Expiration><Date>2030-01-01T00:00:00.5Z</Date></Expiration>", "midnight"),
    ("<Expiration><Date>2030-01-01T00:00:00+00:00</Date></Expiration>", "midnight"),
    ("<Expiration><Days>x</Days></Expiration>", "invalid digit"),
    ("<Expiration><Days>-3</Days></Expiration>", "Days must be positive integer"),
    ("<Expiration><Days></Days></Expiration>", "Days must be positive integer"),
    ("<Expiration><ExpiredObjectDeleteMarker>maybe</ExpiredObjectDeleteMarker></Expiration>", "strconv.ParseBool"),
];

const EXPIRATIONS_ALLOWED: [&str; 4] = [
    "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>",
    "<Expiration><Date>2030-01-01T00:00:00z</Date></Expiration>",
    "<Expiration><Date>2030-01-01T00:00:00Z</Date></Expiration>",
    "<Expiration><Days>7</Days><ExpiredObjectAllVersions>1</ExpiredObjectAllVersions></Expiration>",
];

#[test]
fn expiration_elements_are_validated() {
    for (expiration, needle) in EXPIRATION_REFUSALS {
        refused(&rule_with(expiration), needle);
    }
    for allowed in EXPIRATIONS_ALLOWED {
        accepted(&rule_with(allowed));
    }
}

#[test]
fn delete_marker_flags_use_the_go_boolean_syntax() {
    let spellings = [
        ("1", true),
        ("t", true),
        ("T", true),
        ("true", true),
        ("TRUE", true),
        ("True", true),
        ("0", false),
        ("f", false),
        ("F", false),
        ("false", false),
        ("FALSE", false),
        ("False", false),
        ("", false),
    ];
    for (text, want) in spellings {
        let expiration = format!("<Expiration><Days>1</Days><ExpiredObjectAllVersions>{text}</ExpiredObjectAllVersions></Expiration>");
        let lifecycle = accepted(&rule_with(&expiration));
        let flag = &lifecycle.rules[0].expiration.delete_all;
        assert!(flag.set && flag.val == want, "{text:?}");
    }
}

#[test]
fn transition_elements_are_validated() {
    let cases = [
        ("<Transition><Days>-1</Days><StorageClass>X</StorageClass></Transition>", "Days must be 0 or greater"),
        ("<Transition><Date>junk</Date><StorageClass>X</StorageClass></Transition>", "ISO 8601"),
        ("<Transition><Date>2030-01-01T05:00:00Z</Date><StorageClass>X</StorageClass></Transition>", "midnight"),
        ("<Transition><Date>2030-01-01T00:07:00Z</Date><StorageClass>X</StorageClass></Transition>", "midnight"),
        ("<Transition><Date>2030-01-01T00:00:07Z</Date><StorageClass>X</StorageClass></Transition>", "midnight"),
        ("<Transition><Date>2030-01-01T00:00:00.25Z</Date><StorageClass>X</StorageClass></Transition>", "midnight"),
        ("<Transition><Date>2030-01-01T00:00:00+00:00</Date><StorageClass>X</StorageClass></Transition>", "midnight"),
        ("<Transition><Date>2030-01-01T00:00:00Z</Date><Days>3</Days><StorageClass>X</StorageClass></Transition>", "Exactly one of Days"),
        ("<Transition><Days>3</Days></Transition>", "not well-formed"),
        ("<NoncurrentVersionTransition><NoncurrentDays>3</NoncurrentDays></NoncurrentVersionTransition>", "not well-formed"),
        (
            "<NoncurrentVersionTransition><NoncurrentDays>-1</NoncurrentDays><StorageClass>X</StorageClass></NoncurrentVersionTransition>",
            "Days must be 0 or greater",
        ),
    ];
    for (transition, needle) in cases {
        refused(&rule_with(transition), needle);
    }
    for allowed in [
        "<Transition><Date>2030-01-01T00:00:00Z</Date><StorageClass>X</StorageClass></Transition>",
        "<Transition><Date>2030-01-01T00:00:00z</Date><StorageClass>X</StorageClass></Transition>",
        "<Transition><Days>0</Days><StorageClass>X</StorageClass></Transition>",
        "<NoncurrentVersionTransition><NoncurrentDays>0</NoncurrentDays><StorageClass>X</StorageClass></NoncurrentVersionTransition>",
    ] {
        accepted(&rule_with(allowed));
    }
}

#[test]
fn noncurrent_expiration_elements_are_validated() {
    let cases = [
        ("<NoncurrentVersionExpiration></NoncurrentVersionExpiration>", "not well-formed"),
        (
            "<NoncurrentVersionExpiration><NoncurrentDays>0</NoncurrentDays></NoncurrentVersionExpiration>",
            "Days must be positive integer",
        ),
        (
            "<NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays><NewerNoncurrentVersions>-1</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
            "not well-formed",
        ),
    ];
    for (expiration, needle) in cases {
        refused(&rule_with(expiration), needle);
    }
    let only_versions =
        accepted(&rule_with("<NoncurrentVersionExpiration><NewerNoncurrentVersions>3</NewerNoncurrentVersions></NoncurrentVersionExpiration>"));
    assert_eq!(only_versions.rules[0].noncurrent_version_expiration.newer_noncurrent_versions, 3);
    let legacy = accepted(&rule_with(
        "<NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays><MaxNoncurrentVersions>5</MaxNoncurrentVersions></NoncurrentVersionExpiration>",
    ));
    assert_eq!(legacy.rules[0].noncurrent_version_expiration.newer_noncurrent_versions, 5, "the older element name reads as the newer one");
    let negative_days = NoncurrentVersionExpiration { noncurrent_days: ExpirationDays(-1), set: true, ..Default::default() };
    assert!(negative_days.ensure_valid().is_err());
    assert!(NoncurrentVersionExpiration::default().ensure_valid().is_ok(), "an absent element is valid");
}

#[test]
fn delete_marker_expiration_elements_are_validated() {
    let positive = "Days must be a positive integer with DelMarkerExpiration";
    refused(&rule_with("<DelMarkerExpiration><Days>0</Days></DelMarkerExpiration>"), positive);
    refused(&rule_with("<DelMarkerExpiration></DelMarkerExpiration>"), positive);
    let tagged = "<Filter><Tag><Key>k</Key><Value>v</Value></Tag></Filter><DelMarkerExpiration><Days>3</Days></DelMarkerExpiration>";
    refused(&rule_with(tagged), "cannot have tags based filtering");
    let tagged_and = "<Filter><And><Prefix>p</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And></Filter>\
                      <DelMarkerExpiration><Days>3</Days></DelMarkerExpiration>";
    refused(&rule_with(tagged_and), "cannot have tags based filtering");
    accepted(&rule_with("<DelMarkerExpiration><Days>3</Days></DelMarkerExpiration>"));
}

#[test]
fn rules_are_validated() {
    let long_id = "x".repeat(256);
    refused(&format!("<Rule><ID>{long_id}</ID><Status>Enabled</Status>{EXPIRE}</Rule>"), "ID length is limited");
    accepted(&format!("<Rule><ID>{}</ID><Status>Enabled</Status>{EXPIRE}</Rule>", "x".repeat(255)));
    refused(&format!("<Rule><ID>r</ID>{EXPIRE}</Rule>"), "Status should not be empty");
    refused("<Rule><ID>r</ID><Status>Enabled</Status></Rule>", "not well-formed");
    refused(&rule_with(&format!("<Prefix>a/</Prefix><Filter><Prefix>b/</Prefix></Filter>{EXPIRE}")), "not well-formed");
    accepted(&rule_with(&format!("<Prefix>a/</Prefix><Filter></Filter>{EXPIRE}")));
    accepted(&rule_with(&format!("<Prefix>a/</Prefix>{EXPIRE}")));
}

#[test]
fn a_rule_finds_its_prefix_wherever_it_is_written() {
    let prefixes = [
        (format!("<Prefix>old/</Prefix>{EXPIRE}"), "old/"),
        (format!("<Filter><Prefix>new/</Prefix></Filter>{EXPIRE}"), "new/"),
        (format!("<Filter><And><Prefix>and/</Prefix><Tag><Key>k</Key><Value>v</Value></Tag></And></Filter>{EXPIRE}"), "and/"),
        (format!("<Filter></Filter>{EXPIRE}"), ""),
    ];
    for (parts, want) in prefixes {
        assert_eq!(accepted(&rule_with(&parts)).rules[0].get_prefix(), want, "{parts}");
    }
}

#[test]
fn filters_are_validated() {
    for (parts, needle) in invalid_filter_cases() {
        refused(&rule_with(&parts), needle);
    }
    for allowed in valid_filter_documents() {
        accepted(&rule_with(&allowed));
    }
    assert!(Filter::default().ensure_valid().is_err(), "an absent filter is no filter");
}

fn invalid_filter_cases() -> Vec<(String, &'static str)> {
    let mut cases = invalid_top_level_filters();
    cases.extend(invalid_and_filters());
    cases.extend(invalid_and_filters_with_tags());
    cases
}

fn invalid_top_level_filters() -> Vec<(String, &'static str)> {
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

fn invalid_and_filters() -> Vec<(String, &'static str)> {
    vec![
        (format!("<Filter><And><Prefix>p</Prefix></And></Filter>{EXPIRE}"), "not well-formed"),
        (format!("<Filter><And><ObjectSizeGreaterThan>5</ObjectSizeGreaterThan></And></Filter>{EXPIRE}"), "not well-formed"),
        (format!("<Filter><And><ObjectSizeLessThan>5</ObjectSizeLessThan></And></Filter>{EXPIRE}"), "not well-formed"),
        (format!("<Filter><And><Prefix>p</Prefix><Tag><Value>v</Value></Tag></And></Filter>{EXPIRE}"), "TagKey you have provided is invalid"),
    ]
}

fn invalid_and_filters_with_tags() -> Vec<(String, &'static str)> {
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

fn valid_filter_documents() -> Vec<String> {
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

#[test]
fn malformed_numbers_and_flags_are_refused_wherever_they_appear() {
    let cases = [
        ("<Filter><ObjectSizeGreaterThan>x</ObjectSizeGreaterThan></Filter>", "invalid digit"),
        ("<Filter><And><ObjectSizeGreaterThan>x</ObjectSizeGreaterThan></And></Filter>", "invalid digit"),
        ("<Filter><And><ObjectSizeLessThan>x</ObjectSizeLessThan></And></Filter>", "invalid digit"),
        ("<Filter><And><Tag><Bogus/></Tag></And></Filter>", "unknown XML Tag"),
        ("<Expiration><Days>1</Days><ExpiredObjectAllVersions>maybe</ExpiredObjectAllVersions></Expiration>", "strconv.ParseBool"),
        ("<Transition><Days>x</Days><StorageClass>S</StorageClass></Transition>", "invalid digit"),
        ("<NoncurrentVersionExpiration><NoncurrentDays>x</NoncurrentDays></NoncurrentVersionExpiration>", "invalid digit"),
        ("<NoncurrentVersionExpiration><NewerNoncurrentVersions>x</NewerNoncurrentVersions></NoncurrentVersionExpiration>", "invalid digit"),
        ("<NoncurrentVersionExpiration><MaxNoncurrentVersions>x</MaxNoncurrentVersions></NoncurrentVersionExpiration>", "invalid digit"),
        ("<NoncurrentVersionTransition><NoncurrentDays>x</NoncurrentDays><StorageClass>S</StorageClass></NoncurrentVersionTransition>", "invalid digit"),
        ("<DelMarkerExpiration><Days>x</Days></DelMarkerExpiration>", "invalid digit"),
    ];
    for (parts, needle) in cases {
        refused(&rule_with(parts), needle);
    }
}

#[test]
fn expiry_is_reported_for_rules_that_expire_something() {
    assert!(!Lifecycle::default().has_expiry());
    let transition_only = accepted(&rule_with("<Transition><Days>1</Days><StorageClass>S</StorageClass></Transition>"));
    assert!(!transition_only.has_expiry());
    for expiring in [
        EXPIRE,
        "<Expiration><Date>2030-01-01T00:00:00Z</Date></Expiration>",
        "<NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays></NoncurrentVersionExpiration>",
    ] {
        assert!(accepted(&rule_with(expiring)).has_expiry(), "{expiring}");
    }
}

#[test]
fn the_parser_that_names_rules_keeps_given_names_and_reports_errors() {
    let document = s3_doc("LifecycleConfiguration", &rule_with(EXPIRE));
    assert_eq!(parse_lifecycle_config_with_id(document.as_bytes()).expect("parse").rules[0].id, "r");
    assert!(parse_lifecycle_config_with_id(&b"<LifecycleConfiguration><Rule>"[..]).is_err());
}

#[test]
fn unvalidated_documents_marshal_what_they_hold() {
    let lifecycle = parse(
        "<Rule><ID>a</ID><Status>Enabled</Status><Filter><Prefix>q/</Prefix><ObjectSizeGreaterThan>7</ObjectSizeGreaterThan>         <ObjectSizeLessThan>9</ObjectSizeLessThan></Filter><Transition><Days>3</Days></Transition>         <NoncurrentVersionExpiration><NewerNoncurrentVersions>4</NewerNoncurrentVersions></NoncurrentVersionExpiration></Rule>         <Rule><ID>b</ID><Status>Enabled</Status><Filter><And><Prefix>p</Prefix><Tag><Value>v</Value></Tag><Tag><Key>k</Key></Tag></And></Filter>         <NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays></NoncurrentVersionExpiration></Rule>",
    )
    .expect("parse");
    let text = String::from_utf8(lifecycle.marshal_xml_bytes().expect("marshal")).expect("utf-8");
    for part in [
        "<Filter><Prefix>q/</Prefix><ObjectSizeLessThan>9</ObjectSizeLessThan><ObjectSizeGreaterThan>7</ObjectSizeGreaterThan></Filter>",
        "<Transition><Days>3</Days></Transition>",
        "<NoncurrentVersionExpiration><NewerNoncurrentVersions>4</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
        "<Tag><Value>v</Value></Tag>",
        "<Tag><Key>k</Key></Tag>",
        "<NoncurrentVersionExpiration><NoncurrentDays>2</NoncurrentDays></NoncurrentVersionExpiration>",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
}
