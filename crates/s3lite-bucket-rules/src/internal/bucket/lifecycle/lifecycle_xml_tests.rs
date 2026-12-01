use super::*;
use crate::internal::bucket::object::lock::Retention;
use std::collections::HashMap;
use std::io::{self, Read};

fn document(rules: &str) -> String {
    format!("<LifecycleConfiguration>{rules}</LifecycleConfiguration>")
}

fn enabled_rule(fields: &str) -> String {
    format!("<Rule><Status>Enabled</Status>{fields}</Rule>")
}

fn parse_fields(fields: &str) -> anyhow::Result<Lifecycle> {
    Lifecycle::unmarshal_xml_bytes(document(&enabled_rule(fields)).as_bytes())
}

const DAYS: &str = "<Expiration><Days>14</Days></Expiration>";
const TAG: &str = "<Tag><Key>team</Key><Value>archive</Value></Tag>";
const TRANSITION: &str = "<Transition><Days>2</Days><StorageClass>COLD</StorageClass></Transition>";

#[test]
fn legacy_lifecycle_xml_round_trips_supported_actions_and_metadata() {
    let xml = br#"<?xml version="1.0"?>
        <!DOCTYPE BucketLifecycleConfiguration>
        <s3:BucketLifecycleConfiguration xmlns:s3="urn:s3">
          <ExpiryUpdatedAt>2026-11-29T18:00:00+01:00</ExpiryUpdatedAt>
          <AccessTierQuota><Retired>1</Retired></AccessTierQuota>
          <Rule><ID><![CDATA[a&<>"']]>&#x9;&#xA;&#xD;</ID><Status>Enabled</Status><Prefix>logs/</Prefix>
            <Expiration><Days>7</Days><ExpiredObjectAllVersions>False</ExpiredObjectAllVersions><Retired/></Expiration>
            <NoncurrentVersionExpiration><NoncurrentDays>3</NoncurrentDays><MaxNoncurrentVersions>2</MaxNoncurrentVersions><Retired/></NoncurrentVersionExpiration>
            <NoncurrentVersionTransition><NoncurrentDays>0</NoncurrentDays><StorageClass>ARCHIVE</StorageClass><Retired/></NoncurrentVersionTransition>
            <Transition><Days>2</Days><StorageClass>COLD</StorageClass><Retired/></Transition><Retired/>
          </Rule>
          <?other instruction?>
          <Rule><Status>Disabled</Status><Filter><Prefix>archive/</Prefix></Filter><DelMarkerExpiration><Days>4</Days><Retired/></DelMarkerExpiration></Rule>
        </s3:BucketLifecycleConfiguration>"#;
    let lifecycle = Lifecycle::unmarshal_xml_bytes(xml).unwrap();
    lifecycle.ensure_valid(&Retention::default()).unwrap();
    assert_eq!(
        lifecycle.expiry_updated_at.unwrap().to_rfc3339_nano(),
        "2026-11-29T17:00:00Z"
    );
    assert!(lifecycle.has_expiry());
    let old = &lifecycle.rules[0];
    assert_eq!(old.get_prefix(), "logs/");
    assert_eq!(old.noncurrent_version_expiration.newer_noncurrent_versions, 2);
    assert_eq!(old.noncurrent_version_transition.noncurrent_days.0, 0);
    assert_eq!(lifecycle.rules[1].get_prefix(), "archive/");
    let filtered = old.clone_non_transition();
    assert_eq!(filtered.get_prefix(), "logs/");
    assert!(filtered.transition.is_null() && filtered.noncurrent_version_transition.is_null());
    assert!(!filtered.expiration.is_null());
    let encoded = String::from_utf8(lifecycle.marshal_xml_bytes().unwrap()).unwrap();
    assert!(encoded.starts_with("<LifecycleConfiguration>"));
    assert!(encoded.contains("<ID>a&amp;&lt;&gt;&#34;&#39;&#x9;&#xA;&#xD;</ID>"));
    assert!(encoded.contains("<NewerNoncurrentVersions>2</NewerNoncurrentVersions>"));
    assert!(encoded.contains("<ExpiryUpdatedAt>2026-11-29T17:00:00Z</ExpiryUpdatedAt>"));
    assert!(!encoded.contains("AccessTierQuota") && !encoded.contains("MaxNoncurrentVersions"));
    let parsed = Lifecycle::unmarshal_xml_bytes(encoded.as_bytes()).unwrap();
    assert_eq!(parsed.marshal_xml_bytes().unwrap(), encoded.as_bytes());
    let with_ids = parse_lifecycle_config_with_id(xml.as_slice()).unwrap();
    assert_eq!(with_ids.rules[0].id, old.id);
    assert!(uuid::Uuid::parse_str(&with_ids.rules[1].id).is_ok());
}

#[test]
fn lifecycle_reader_reports_xml_boundaries_and_preserves_input_errors() {
    for (xml, diagnostic) in [
        ("", "EOF"),
        ("<!-- unfinished", "XML syntax error"),
        ("<Unknown/>", "expected element type <LifecycleConfiguration>"),
        (
            "<LifecycleConfiguration><Unknown/></LifecycleConfiguration>",
            "expected element type <Rule>",
        ),
        (
            "<LifecycleConfiguration><Rule></LifecycleConfiguration>",
            "XML syntax error",
        ),
        ("<LifecycleConfiguration><Rule>", "unexpected EOF"),
        (
            "<LifecycleConfiguration><Rule>&unknown;</Rule></LifecycleConfiguration>",
            "unknown",
        ),
    ] {
        let failure = Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).unwrap_err().to_string();
        assert!(failure.contains(diagnostic), "{xml:?}: {failure}");
    }
    assert!(
        Lifecycle::unmarshal_xml_bytes(
            b"<LifecycleConfiguration><ExpiryUpdatedAt>not a date</ExpiryUpdatedAt></LifecycleConfiguration>"
        )
        .is_err()
    );
    assert!(parse_lifecycle_config_with_id(b"<LifecycleConfiguration>".as_slice()).is_err());
    struct Unreadable;
    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("lifecycle document unavailable"))
        }
    }
    assert!(
        parse_lifecycle_config(Unreadable)
            .unwrap_err()
            .to_string()
            .contains("lifecycle document unavailable")
    );
}

#[test]
fn lifecycle_action_elements_report_invalid_dates_scalars_and_combinations() {
    for (fields, diagnostic) in [
        ("<Expiration><Days>0</Days></Expiration>", "Days must be positive"),
        ("<Expiration><Days/></Expiration>", "Days must be positive"),
        ("<Expiration><Days>14.5</Days></Expiration>", "invalid digit"),
        ("<Expiration><Date>tomorrow</Date></Expiration>", "ISO 8601"),
        (
            "<Expiration><ExpiredObjectAllVersions>yes</ExpiredObjectAllVersions></Expiration>",
            "invalid syntax",
        ),
        (
            "<Expiration><ExpiredObjectDeleteMarker>yes</ExpiredObjectDeleteMarker></Expiration>",
            "invalid syntax",
        ),
        (
            "<Transition><Days>-1</Days><StorageClass>COLD</StorageClass></Transition>",
            "Days must be 0 or greater",
        ),
        ("<Transition><Days>today</Days></Transition>", "invalid digit"),
        ("<Transition><Date>tomorrow</Date></Transition>", "ISO 8601"),
        ("<DelMarkerExpiration/>", "positive integer with DelMarkerExpiration"),
        (
            "<DelMarkerExpiration><Days>never</Days></DelMarkerExpiration>",
            "invalid digit",
        ),
        (
            "<NoncurrentVersionExpiration><NoncurrentDays>soon</NoncurrentDays></NoncurrentVersionExpiration>",
            "invalid digit",
        ),
        (
            "<NoncurrentVersionExpiration><NewerNoncurrentVersions>few</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
            "invalid digit",
        ),
        (
            "<NoncurrentVersionExpiration><MaxNoncurrentVersions>many</MaxNoncurrentVersions></NoncurrentVersionExpiration>",
            "invalid digit",
        ),
        (
            "<NoncurrentVersionTransition><NoncurrentDays>soon</NoncurrentDays></NoncurrentVersionTransition>",
            "invalid digit",
        ),
    ] {
        let failure = parse_fields(fields).unwrap_err().to_string();
        assert!(failure.contains(diagnostic), "{fields}: {failure}");
    }
    for action in ["Expiration", "Transition"] {
        for date in [
            "2026-12-01T03:00:00Z",
            "2026-12-01T00:01:00Z",
            "2026-12-01T00:00:01Z",
            "2026-12-01T00:00:00.1Z",
            "2026-12-01T00:00:00+00:00",
        ] {
            let fields = format!("<{action}><Date>{date}</Date></{action}>");
            assert!(parse_fields(&fields).unwrap_err().to_string().contains("midnight GMT"));
        }
    }
    for (fields, diagnostic) in [
        ("", "published schema"),
        ("<Expiration/>", "published schema"),
        (
            "<Expiration><Days>2</Days><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>",
            "Delete marker cannot be specified",
        ),
        (
            "<Expiration><Days>2</Days><Date>2026-12-01T00:00:00Z</Date></Expiration>",
            "Exactly one",
        ),
        (
            "<Expiration><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>",
            "with ExpiredObjectAllVersions",
        ),
        ("<Transition><Days>1</Days></Transition>", "published schema"),
        (
            "<Transition><Days>1</Days><Date>2026-12-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition>",
            "Exactly one",
        ),
        ("<NoncurrentVersionExpiration/>", "published schema"),
        (
            "<NoncurrentVersionExpiration><NewerNoncurrentVersions>-1</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
            "published schema",
        ),
        (
            "<NoncurrentVersionTransition><NoncurrentDays>2</NoncurrentDays></NoncurrentVersionTransition>",
            "published schema",
        ),
    ] {
        let failure = parse_fields(fields)
            .unwrap()
            .ensure_valid(&Retention::default())
            .unwrap_err()
            .to_string();
        assert!(failure.contains(diagnostic), "{fields}: {failure}");
    }
    for fields in [
        "<Expiration><ExpiredObjectDeleteMarker/></Expiration>",
        "<Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration>",
        "<Expiration><Date>2026-12-01T00:00:00Z</Date></Expiration>",
        "<Transition><Date>2026-12-01T00:00:00Z</Date><StorageClass>COLD</StorageClass></Transition>",
        "<Transition><Days/><StorageClass>COLD</StorageClass></Transition>",
        "<NoncurrentVersionExpiration><NoncurrentDays>1</NoncurrentDays><NewerNoncurrentVersions/></NoncurrentVersionExpiration>",
        "<NoncurrentVersionExpiration><NewerNoncurrentVersions>1</NewerNoncurrentVersions></NoncurrentVersionExpiration>",
        "<NoncurrentVersionTransition><StorageClass>COLD</StorageClass></NoncurrentVersionTransition>",
    ] {
        let policy = parse_fields(fields).unwrap();
        policy.ensure_valid(&Retention::default()).unwrap();
        let encoded = policy.marshal_xml_bytes().unwrap();
        Lifecycle::unmarshal_xml_bytes(&encoded)
            .unwrap()
            .ensure_valid(&Retention::default())
            .unwrap();
    }
    assert!(
        NoncurrentVersionExpiration {
            noncurrent_days: ExpirationDays(-1),
            set: true,
            ..Default::default()
        }
        .ensure_valid()
        .is_err()
    );
}

#[test]
fn lifecycle_filter_validation_checks_the_combination_and_object_boundaries() {
    let group = format!(
        "<Filter><And><Prefix>reports/</Prefix><ObjectSizeGreaterThan>16</ObjectSizeGreaterThan><ObjectSizeLessThan>1024</ObjectSizeLessThan>{TAG}<Tag><Key>kind</Key><Value>audit report</Value></Tag><Retired/></And></Filter>{TRANSITION}"
    );
    let policy = parse_fields(&group).unwrap();
    policy.ensure_valid(&Retention::default()).unwrap();
    assert_eq!(policy.rules[0].get_prefix(), "reports/");
    let filter = &policy.rules[0].filter;
    assert_eq!(filter.and.tags[0].to_string(), "team=archive");
    assert!(filter.test_tags("team=archive&kind=audit+report&extra=value"));
    assert!(!filter.test_tags("team=archive"));
    assert!(!filter.test_tags("team=archive&kind=wrong"));
    assert!(filter.by_size(17) && filter.by_size(1023));
    assert!(!filter.by_size(16) && !filter.by_size(1024));
    let encoded = String::from_utf8(policy.marshal_xml_bytes().unwrap()).unwrap();
    assert!(
        encoded
            .contains("<ObjectSizeGreaterThan>16</ObjectSizeGreaterThan><ObjectSizeLessThan>1024</ObjectSizeLessThan>")
    );
    assert!(!encoded.contains("Retired"));
    let cached = Filter {
        cached_tags: Some(HashMap::from([("tier".into(), "warm".into())])),
        ..Default::default()
    };
    assert!(cached.test_tags("tier=warm"));
    assert!(!cached.test_tags("tier=cool"));

    for (fields, diagnostic) in [
        ("<Filter><Bogus/></Filter>", "unknown XML Tag"),
        (
            "<Filter><Tag><Key>a</Key><Key>b</Key></Tag></Filter>",
            "duplicated XML Tag",
        ),
        ("<Filter><Tag><Invalid/></Tag></Filter>", "unknown XML Tag"),
        (
            "<Filter><ObjectSizeGreaterThan>large</ObjectSizeGreaterThan></Filter>",
            "invalid digit",
        ),
        (
            "<Filter><ObjectSizeLessThan>small</ObjectSizeLessThan></Filter>",
            "invalid digit",
        ),
        (
            "<Filter><And><ObjectSizeGreaterThan>large</ObjectSizeGreaterThan></And></Filter>",
            "invalid digit",
        ),
        (
            "<Filter><And><ObjectSizeLessThan>small</ObjectSizeLessThan></And></Filter>",
            "invalid digit",
        ),
        (
            "<Filter><And><Tag><Key>a</Key><Invalid/></Tag></And></Filter>",
            "unknown XML Tag",
        ),
    ] {
        let failure = parse_fields(&format!("{fields}{DAYS}")).unwrap_err().to_string();
        assert!(failure.contains(diagnostic), "{fields}: {failure}");
    }
    for (fields, diagnostic) in [
        (
            "<Prefix>old/</Prefix><Filter><Prefix>new/</Prefix></Filter>".to_owned(),
            "published schema",
        ),
        (
            format!("<Filter><Prefix>reports/</Prefix>{TAG}</Filter>"),
            "exactly one",
        ),
        (
            "<Filter><ObjectSizeLessThan>-1</ObjectSizeLessThan></Filter>".into(),
            "published schema",
        ),
        (
            "<Filter><ObjectSizeGreaterThan>-1</ObjectSizeGreaterThan></Filter>".into(),
            "published schema",
        ),
        (
            "<Filter><And><Prefix>reports/</Prefix></And></Filter>".into(),
            "published schema",
        ),
        (format!("<Filter><And>{TAG}{TAG}</And></Filter>"), "Duplicate Tag Keys"),
        (
            format!(
                "<Filter><And><Prefix>reports/</Prefix>{TAG}<ObjectSizeLessThan>-3</ObjectSizeLessThan></And></Filter>"
            ),
            "published schema",
        ),
        (
            format!(
                "<Filter><And><Prefix>reports/</Prefix>{TAG}<ObjectSizeGreaterThan>-3</ObjectSizeGreaterThan></And></Filter>"
            ),
            "published schema",
        ),
        (
            "<Filter><And><Prefix>reports/</Prefix><Tag><Key/></Tag></And></Filter>".into(),
            "TagKey",
        ),
        (
            format!("<Filter><Tag><Key>{}</Key></Tag></Filter>", "a".repeat(129)),
            "TagKey",
        ),
        (
            format!(
                "<Filter><Tag><Key>team</Key><Value>{}</Value></Tag></Filter>",
                "a".repeat(257)
            ),
            "TagValue",
        ),
    ] {
        let failure = parse_fields(&format!("{fields}{DAYS}"))
            .unwrap()
            .ensure_valid(&Retention::default())
            .unwrap_err()
            .to_string();
        assert!(failure.contains(diagnostic), "{fields}: {failure}");
    }

    assert!(Filter::default().ensure_valid().is_err());
    for (field, expected) in [
        (
            "<Filter><ObjectSizeLessThan>10</ObjectSizeLessThan></Filter>".into(),
            [true, false],
        ),
        (
            "<Filter><ObjectSizeGreaterThan>8</ObjectSizeGreaterThan></Filter>".into(),
            [true, true],
        ),
        ("<Filter/>".into(), [true, true]),
        (format!("<Filter>{TAG}</Filter>"), [true, true]),
    ] {
        let policy = parse_fields(&format!("{field}{DAYS}")).unwrap();
        policy.ensure_valid(&Retention::default()).unwrap();
        let filter = &policy.rules[0].filter;
        assert_eq!([filter.by_size(9), filter.by_size(10)], expected);
        assert!(policy.marshal_xml_bytes().is_ok());
    }
    let lower = parse_fields(&format!(
        "<Filter><ObjectSizeGreaterThan>8</ObjectSizeGreaterThan></Filter>{DAYS}"
    ))
    .unwrap();
    assert!(!lower.rules[0].filter.by_size(8));
}

#[test]
fn lifecycle_xml_scalar_fields_keep_direct_text_and_preserve_optional_elements() {
    let rule = parse_fields(&format!(
        "<ID>re<Legacy>ignored</Legacy><!-- hidden -->ports</ID><Prefix>logs/</Prefix><Filter/>{DAYS}"
    ))
    .unwrap();
    rule.ensure_valid(&Retention::default()).unwrap();
    assert_eq!(rule.rules[0].id, "reports");
    assert_eq!(rule.rules[0].prefix.to_string(), "logs/");
    let tag = Tag {
        key: "team".into(),
        ..Default::default()
    };
    assert_eq!(xml_marshal(&tag, "Tag").unwrap(), "<Tag><Key>team</Key></Tag>");
    assert_eq!(xml_marshal(&Tag::default(), "Tag").unwrap(), "<Tag></Tag>");
    let minimum = And {
        object_size_greater_than: 2,
        ..Default::default()
    };
    assert!(!minimum.is_empty());
    assert_eq!(
        xml_marshal(&minimum, "And").unwrap(),
        "<And><ObjectSizeGreaterThan>2</ObjectSizeGreaterThan></And>"
    );
    let maximum = And {
        object_size_less_than: 2,
        ..Default::default()
    };
    assert!(!maximum.is_empty());
    assert!(maximum.by_size(1));
    assert_eq!(
        xml_marshal(&maximum, "And").unwrap(),
        "<And><ObjectSizeLessThan>2</ObjectSizeLessThan></And>"
    );
    let empty_size = parse_fields(&format!("<Filter><ObjectSizeLessThan/></Filter>{DAYS}")).unwrap();
    assert!(empty_size.ensure_valid(&Retention::default()).is_ok());
    let no_tier = parse_fields("<Transition><Days>12</Days></Transition>").unwrap();
    assert!(no_tier.ensure_valid(&Retention::default()).is_err());
    assert!(
        !String::from_utf8(no_tier.marshal_xml_bytes().unwrap())
            .unwrap()
            .contains("StorageClass")
    );
}

#[test]
fn lifecycle_validation_errors_retain_their_diagnostic_when_copied_for_api_mapping() {
    let error = Lifecycle::default().ensure_valid(&Retention::default()).unwrap_err();
    let typed = error.downcast_ref::<Error>().unwrap();
    assert_eq!(
        typed.clone().error(),
        "Lifecycle configuration should have at least one rule"
    );
    assert_eq!(std::error::Error::source(typed).unwrap().to_string(), typed.error());
    assert_eq!(Error { err: None }.error(), "lifecycle: cause <nil>");
}

#[test]
fn lifecycle_configuration_rejects_duplicate_rules_and_expiration_on_locked_buckets() {
    let unlocked = Retention::default();
    let locked = Retention {
        lock_enabled: true,
        ..Retention::default()
    };
    let good = parse_fields(&format!("<ID>logs</ID>{DAYS}")).unwrap();
    assert!(good.ensure_valid(&locked).is_ok());
    let old = &good.rules[0];
    for (policy, diagnostic) in [
        (Lifecycle::default(), "at least one rule"),
        (
            Lifecycle {
                rules: vec![old.clone(); 1001],
                ..Default::default()
            },
            "1000 rules",
        ),
        (
            Lifecycle {
                rules: vec![old.clone(); 2],
                ..Default::default()
            },
            "Rule ID must be unique",
        ),
        (
            Lifecycle {
                rules: vec![Rule {
                    id: "x".repeat(256),
                    ..old.clone()
                }],
                ..Default::default()
            },
            "255 characters",
        ),
        (
            Lifecycle {
                rules: vec![Rule {
                    status: String::new(),
                    ..old.clone()
                }],
                ..Default::default()
            },
            "Status should not be empty",
        ),
        (
            Lifecycle {
                rules: vec![Rule {
                    status: "Unknown".into(),
                    ..old.clone()
                }],
                ..Default::default()
            },
            "Status must be set",
        ),
    ] {
        assert!(
            policy
                .ensure_valid(&unlocked)
                .unwrap_err()
                .to_string()
                .contains(diagnostic)
        );
    }
    for fields in [
        "<Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration>",
        "<DelMarkerExpiration><Days>1</Days></DelMarkerExpiration>",
    ] {
        let policy = parse_fields(fields).unwrap();
        assert!(policy.ensure_valid(&unlocked).is_ok());
        assert!(
            policy
                .ensure_valid(&locked)
                .unwrap_err()
                .to_string()
                .contains("object locked bucket")
        );
    }
    let tagged_marker = parse_fields(&format!(
        "<Filter>{TAG}</Filter><DelMarkerExpiration><Days>1</Days></DelMarkerExpiration>"
    ))
    .unwrap();
    assert!(
        tagged_marker
            .ensure_valid(&unlocked)
            .unwrap_err()
            .to_string()
            .contains("tags based filtering")
    );
}
