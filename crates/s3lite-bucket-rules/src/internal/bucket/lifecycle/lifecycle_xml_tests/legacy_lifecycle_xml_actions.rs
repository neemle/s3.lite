use super::*;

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
