use crate::common::*;
use s3lite_bucket_rules::internal::bucket::lifecycle::*;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::lifecycle_documents::invalid_filters::{invalid_and_filters, invalid_and_filters_with_tags, invalid_top_level_filters, valid_filter_documents};
use crate::lifecycle_documents::constants::{ALL_ELEMENTS_DOCUMENT, EXPIRATIONS_ALLOWED, EXPIRATION_REFUSALS, EXPIRE, MARSHALLED_PARTS};

pub(super) fn rule_with(parts: &str) -> String {
    format!("<Rule><ID>r</ID><Status>Enabled</Status>{parts}</Rule>")
}

pub(super) fn parse(rules: &str) -> anyhow::Result<Lifecycle> {
    parse_lifecycle_config(s3_doc("LifecycleConfiguration", rules).as_bytes())
}

fn check(rules: &str) -> anyhow::Result<Lifecycle> {
    let lifecycle = parse(rules)?;
    lifecycle.ensure_valid(&lock::Retention::default())?;
    Ok(lifecycle)
}

/// Asserts that the document is refused, while parsing or while validating, with a message containing `needle`.
pub(super) fn refused(rules: &str, needle: &str) {
    let error = check(rules).expect_err(rules);
    assert!(error.to_string().contains(needle), "{rules}: {error}");
}

pub(super) fn accepted(rules: &str) -> Lifecycle {
    check(rules).unwrap_or_else(|error| panic!("{rules}: {error}"))
}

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
