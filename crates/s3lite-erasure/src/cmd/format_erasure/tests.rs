use super::host_warnings;

fn drives(hosts: &[&str]) -> Vec<(String, String)> {
    hosts.iter().enumerate().map(|(index, host)| (host.to_string(), format!("drive-{index}"))).collect()
}

#[test]
fn a_set_within_the_limit_has_nothing_to_warn_about() {
    assert!(host_warnings(0, 2, &drives(&["a", "a", "b", "b"])).is_empty());
}

#[test]
fn one_host_with_too_many_drives_gets_a_warning_and_the_local_host_has_a_name() {
    let lines = host_warnings(0, 2, &drives(&["", "", ""]));
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("Host local has more than 2 drives of set"), "{lines:?}");
}

#[test]
fn a_crowded_host_among_several_is_preceded_by_the_drives_of_the_set() {
    let lines = host_warnings(1, 1, &drives(&["a", "a", "b"]));
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert_eq!(lines[0], " * Set 2:");
    assert_eq!(lines[1..4], ["   - Drive: drive-0", "   - Drive: drive-1", "   - Drive: drive-2"]);
    assert!(lines[4].contains("Host a has more than 1 drives of set"), "{lines:?}");
}

fn stored_format(sets: &[&[&str]], this: &str) -> super::FormatErasureV3 {
    let mut format = super::FormatErasureV3::default();
    format.format_meta_v1.version = "1".to_string();
    format.format_meta_v1.format = "xl".to_string();
    format.format_meta_v1.id = "00000000-0000-4000-8000-000000000001".to_string();
    format.erasure.version = "3".to_string();
    format.erasure.this = this.to_string();
    format.erasure.distribution_algo = super::FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3.to_string();
    format.erasure.sets = sets
        .iter()
        .map(|set| set.iter().map(|drive| (*drive).to_string()).collect())
        .collect();
    format
}

#[test]
fn erasure_headers_distinguish_backend_and_layout_versions() {
    use super::format_get_backend_erasure_version;

    for (data, expected) in [
        (br#"{"version":"1","format":"xl","xl":{"version":"2"}}"#.as_slice(), "2"),
        (
            br#"{"version":"1","format":"xl-single","xl":{"version":"3"}}"#.as_slice(),
            "3",
        ),
    ] {
        assert_eq!(format_get_backend_erasure_version(data).unwrap(), expected);
    }
    let wrong_meta = br#"{"version":"2","format":"xl","xl":{"version":"3"}}"#;
    assert!(
        format_get_backend_erasure_version(wrong_meta)
            .unwrap_err()
            .to_string()
            .contains("format.Version expected: 1, got: 2")
    );
    let wrong_backend = br#"{"version":"1","format":"fs","xl":{"version":"3"}}"#;
    assert!(
        format_get_backend_erasure_version(wrong_backend)
            .unwrap_err()
            .to_string()
            .contains("found backend type fs")
    );
    assert!(format_get_backend_erasure_version(b"{").is_err());
}

#[test]
fn the_v1_drive_and_jbod_become_the_same_drive_and_order_in_a_v2_set() {
    use super::{
        FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1, FormatErasureV2, format_erasure_migrate_v1_to_v2,
        format_get_backend_erasure_version,
    };

    let legacy = br#"{"version":"1","format":"xl","xl":{"version":"1","drive":"disk-b","jbod":["disk-a","disk-b"]}}"#;
    let migrated = format_erasure_migrate_v1_to_v2(legacy, "1").unwrap();
    assert_eq!(format_get_backend_erasure_version(&migrated).unwrap(), "2");
    let format: FormatErasureV2 = serde_json::from_slice(&migrated).unwrap();
    assert_eq!(format.format_meta_v1.version, "1");
    assert_eq!(format.format_meta_v1.format, "xl");
    assert_eq!(format.erasure.this, "disk-b");
    assert_eq!(
        format.erasure.sets,
        vec![vec!["disk-a".to_string(), "disk-b".to_string()]]
    );
    assert_eq!(
        format.erasure.distribution_algo,
        FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1
    );
    assert!(
        format_erasure_migrate_v1_to_v2(legacy, "3")
            .unwrap_err()
            .to_string()
            .contains("expected 1, found 3")
    );
    assert!(format_erasure_migrate_v1_to_v2(b"not json", "1").is_err());
}

#[test]
fn validation_distinguishes_layout_shape_position_and_identity_errors() {
    use super::{check_format_erasure_value, check_format_erasure_values, format_erasure_v3_check};

    let reference = stored_format(&[&["a", "b"], &["c", "d"]], "c");
    assert!(check_format_erasure_value(&reference, None).is_ok());
    assert!(format_erasure_v3_check(&reference, &reference).is_ok());
    let mut candidate = reference.clone();
    candidate.format_meta_v1.version = "8".to_string();
    assert!(
        check_format_erasure_value(&candidate, None)
            .unwrap_err()
            .to_string()
            .contains("Unsupported version of backend format [8]")
    );
    candidate.format_meta_v1.version = "1".to_string();
    candidate.format_meta_v1.format = "fs".to_string();
    assert!(
        check_format_erasure_value(&candidate, None)
            .unwrap_err()
            .to_string()
            .contains("Unsupported backend format [fs]")
    );
    candidate.format_meta_v1.format = "xl-single".to_string();
    assert!(check_format_erasure_value(&candidate, None).is_ok());
    candidate.erasure.version = "2".to_string();
    assert!(
        check_format_erasure_value(&candidate, None)
            .unwrap_err()
            .to_string()
            .contains("Unsupported Erasure backend format found [2]")
    );

    for (format, detail) in [
        (stored_format(&[&["a", "b"]], "a"), "Expected number of sets"),
        (
            stored_format(&[&["a"], &["c", "d"]], "a"),
            "Each set should be of same size",
        ),
        (stored_format(&[&["a", "b"], &["d", "c"]], "c"), "UUID on positions 1:0"),
        (
            stored_format(&[&["a", "b"], &["c", "d"]], "unknown"),
            "DriveID unknown not found",
        ),
    ] {
        let error = format_erasure_v3_check(&reference, &format).unwrap_err();
        assert!(error.to_string().contains(detail), "{error:#}");
    }

    let disks = [None, None, None, None];
    assert!(check_format_erasure_values(&[Some(reference.clone()), None, None, None], &disks, 2).is_ok());
    for (format, set_len, detail) in [
        (stored_format(&[], ""), 2, "without erasure sets"),
        (stored_format(&[&[]], ""), 2, "without erasure sets"),
        (stored_format(&[&["a", "b"]], "a"), 2, "another erasure deployment"),
        (reference, 3, "already formatted with 2 drives per erasure set"),
    ] {
        let error = check_format_erasure_values(&[None, Some(format), None, None], &disks, set_len).unwrap_err();
        assert!(error.to_string().contains(detail), "{error:#}");
    }
}

#[test]
fn a_reference_format_uses_the_quorum_shape_without_inheriting_drive_identity() {
    use super::get_format_erasure_in_quorum;
    use s3lite_types::domain::types::ErasureError;

    let mut reference = stored_format(&[&["a", "b"], &["c", "d"]], "b");
    reference.info.endpoint = "node-a".to_string();
    let mut same_shape = reference.clone();
    same_shape.erasure.this = "d".to_string();
    let other_geometry = stored_format(&[&["one", "two"]], "one");
    let quorum =
        get_format_erasure_in_quorum(&[Some(reference.clone()), Some(other_geometry), Some(same_shape), None]).unwrap();
    assert_eq!(quorum.erasure.sets, reference.erasure.sets);
    assert_eq!(quorum.format_meta_v1.id, reference.format_meta_v1.id);
    assert_eq!(quorum.drives(), 4);
    assert!(quorum.erasure.this.is_empty() && quorum.info.endpoint.is_empty());
    assert_eq!(reference.erasure.this, "b");
    for formats in [
        vec![None, None],
        vec![Some(reference), None, None, None],
        vec![Some(stored_format(&[], ""))],
    ] {
        let error = get_format_erasure_in_quorum(&formats).unwrap_err();
        assert!(s3lite_errkit::has(&error, &ErasureError::ReadQuorum));
    }
}

#[test]
fn repair_projections_only_rebuild_unformatted_slots_and_keep_healthy_endpoint_metadata() {
    use super::new_heal_format_sets;
    use s3lite_types::cmd::StorageError;

    let reference = stored_format(&[&["a", "b"], &["c", "d"]], "a");
    let mut healthy = reference.clone();
    healthy.info.endpoint = "online-endpoint".to_string();
    let missing_endpoint = reference.clone();
    let formats = [Some(healthy), None, None, Some(missing_endpoint)];
    let errors = [
        None,
        Some(StorageError::UnformattedDisk.into()),
        Some(StorageError::DiskNotFound.into()),
        None,
    ];
    let (repairs, drives) = new_heal_format_sets(&reference, 2, 2, &formats, &errors);
    let repaired = repairs[0][1].as_ref().unwrap();
    assert_eq!(repaired.erasure.this, "b");
    assert_eq!(repaired.erasure.sets, reference.erasure.sets);
    assert_eq!(repaired.format_meta_v1.id, reference.format_meta_v1.id);
    assert_eq!(repaired.erasure.distribution_algo, reference.erasure.distribution_algo);
    assert!(repairs[0][0].is_none() && repairs[1].iter().all(Option::is_none));
    assert_eq!(drives[0][0].endpoint, "online-endpoint");
    assert!(drives[0][1].endpoint.is_empty());
    assert!(drives[1].iter().all(|drive| drive.endpoint.is_empty()));
}

#[tokio::test]
async fn absent_drives_report_their_slots_without_counting_as_unformatted() {
    use super::{count_errs, load_format_erasure_all, quorum_unformatted_disks, should_init_erasure_disks};
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    use s3lite_types::cmd::StorageError;

    let (formats, errors) = load_format_erasure_all(&[None, None], false, &SysDirs::standard()).await;
    assert_eq!(formats.len(), 2);
    assert!(formats.iter().all(Option::is_none));
    assert_eq!(count_errs(&errors, Some(&StorageError::DiskNotFound)), 2);
    assert!(!should_init_erasure_disks(&errors));
    assert!(!quorum_unformatted_disks(&errors));
    let partially_unformatted = [
        Some(StorageError::UnformattedDisk.into()),
        Some(StorageError::UnformattedDisk.into()),
        Some(StorageError::UnformattedDisk.into()),
        None,
    ];
    assert_eq!(count_errs(&partially_unformatted, None), 1);
    assert!(quorum_unformatted_disks(&partially_unformatted));
    assert!(!should_init_erasure_disks(&partially_unformatted));
    let fully_unformatted = [
        Some(StorageError::UnformattedDisk.into()),
        Some(StorageError::UnformattedDisk.into()),
    ];
    assert!(should_init_erasure_disks(&fully_unformatted));
}
