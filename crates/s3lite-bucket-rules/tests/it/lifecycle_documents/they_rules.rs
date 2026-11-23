use crate::common::*;
use s3lite_bucket_rules::internal::bucket::lifecycle::*;
use s3lite_bucket_rules::internal::bucket::object::lock;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use crate::lifecycle_documents::are_validated::{accepted, parse, refused, rule_with};
use crate::lifecycle_documents::constants::EXPIRE;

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
