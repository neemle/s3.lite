use super::*;

/// A configuration with two excluded prefixes and the folder exclusion, as a client sends it.
fn configuration_with_exclusions() -> VersioningConfiguration {
    VersioningConfiguration {
        status: Some(BucketVersioningStatus::from_static(BucketVersioningStatus::ENABLED)),
        excluded_prefixes: Some(vec![
            ExcludedPrefixDto { prefix: Some("tmp/".into()) },
            ExcludedPrefixDto { prefix: Some("cache/".into()) },
        ]),
        exclude_folders: Some(true),
        ..Default::default()
    }
}

#[test]
fn excluded_prefixes_and_folders_are_parsed_from_the_dto() {
    let parsed = parse(&configuration_with_exclusions()).unwrap();
    assert_eq!(parsed.status, "Enabled");
    assert!(parsed.exclude_folders);
    assert_eq!(
        parsed.excluded_prefixes.iter().map(|excluded| excluded.prefix.as_str()).collect::<Vec<_>>(),
        ["tmp/", "cache/"]
    );
    assert!(!parsed.prefix_enabled("tmp/a"), "an excluded prefix is not versioned");
}

#[test]
fn excluded_prefixes_go_back_into_the_dto() {
    let dto = configuration_with_exclusions();
    let parsed = parse(&dto).unwrap();
    assert_eq!(excluded_prefixes_dto(&parsed.excluded_prefixes), dto.excluded_prefixes);
    assert_eq!(excluded_prefixes_dto(&[]), None);
}

#[test]
fn the_document_carries_declaration_status_folders_and_prefixes() {
    let document = String::from_utf8(versioning_document(&configuration_with_exclusions())).unwrap();
    assert!(document.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"), "{document}");
    assert!(document.contains("<ExcludeFolders>true</ExcludeFolders>"), "{document}");
    assert!(document.contains("<ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes><ExcludedPrefixes><Prefix>cache/</Prefix></ExcludedPrefixes>"), "{document}");
    assert!(document.contains("<Status>Enabled</Status>"), "{document}");
}

#[test]
fn more_than_ten_excluded_prefixes_are_malformed() {
    let dto = VersioningConfiguration {
        status: Some(BucketVersioningStatus::from_static(BucketVersioningStatus::ENABLED)),
        excluded_prefixes: Some((0..11).map(|n| ExcludedPrefixDto { prefix: Some(format!("p{n}/")) }).collect()),
        ..Default::default()
    };
    assert!(parse(&dto).is_err());
}

#[test]
fn versioning_configuration_accepts_exactly_ten_exclusions_when_enabled() {
    let prefixes: Vec<_> = (0..10)
        .map(|i| ExcludedPrefixDto {
            prefix: Some(format!("archive/{i}/")),
        })
        .collect();
    let enabled = VersioningConfiguration {
        status: Some(BucketVersioningStatus::from_static(BucketVersioningStatus::ENABLED)),
        excluded_prefixes: Some(prefixes.clone()),
        ..Default::default()
    };
    let versioning = parse(&enabled).unwrap();
    assert!(!versioning.exclude_folders);
    assert_eq!(excluded_prefixes_dto(&versioning.excluded_prefixes), Some(prefixes));
    assert!(!versioning.prefix_enabled("archive/9/photo.jpg"));
    assert!(versioning.prefix_enabled("archive/10/photo.jpg"));

    let suspended = VersioningConfiguration {
        status: Some(BucketVersioningStatus::from_static(BucketVersioningStatus::SUSPENDED)),
        excluded_prefixes: None,
        ..enabled.clone()
    };
    assert!(parse(&suspended).unwrap().suspended());
    for invalid in [
        VersioningConfiguration::default(),
        VersioningConfiguration {
            excluded_prefixes: enabled.excluded_prefixes,
            ..suspended
        },
    ] {
        let error = parse(&invalid).unwrap_err();
        assert_eq!(error.code(), &s3s::S3ErrorCode::MalformedXML);
        assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
    }
}

#[test]
fn versioning_conflict_keeps_its_s3_code_status_and_reason() {
    let description = "An Object Lock configuration is present on this bucket, versioning cannot be suspended.";
    let error = invalid_state(description);
    assert_eq!(
        error.code(),
        &s3s::S3ErrorCode::from_bytes(b"InvalidBucketState").unwrap()
    );
    assert_eq!(error.status_code(), Some(http::StatusCode::BAD_REQUEST));
    assert_eq!(error.message(), Some(description));
}

#[test]
fn the_committed_versioning_bytes_and_timestamp_are_used_in_the_site_update() {
    use base64::Engine as _;

    let xml = br#"<VersioningConfiguration><Status>Enabled</Status></VersioningConfiguration>"#;
    let updated_at = s3lite_time::Timestamp::from_unix(1_735_689_600, 123).unwrap();
    let mut updated = BucketMetadataUpdate {
        updated_at,
        changed: true,
        ..Default::default()
    };
    updated.meta.versioning_config_xml = xml.to_vec();

    let metadata = site_replication_meta("photos", &updated);
    assert_eq!(metadata.type_, SR_BUCKET_META_TYPE_VERSION_CONFIG);
    assert_eq!(metadata.bucket, "photos");
    assert_eq!(metadata.updated_at, updated_at);
    assert_eq!(
        base64::engine::general_purpose::STANDARD
            .decode(metadata.versioning.unwrap())
            .unwrap(),
        xml
    );
    assert!(metadata.object_lock_config.is_none());
    assert!(metadata.replication_config.is_none());
}
