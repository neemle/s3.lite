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
    let document = String::from_utf8(versioning_document(&configuration_with_exclusions()).unwrap()).unwrap();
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
