use super::*;

#[test]
fn the_same_version_read_twice_has_the_same_content() {
    assert!(restore_same_content(&staged_version(), &staged_version()));
}

#[test]
fn any_difference_in_the_bytes_or_their_layout_is_another_content() {
    let changes: Vec<(&str, Box<dyn Fn(&mut FileInfo)>)> = vec![
        ("version", Box::new(|file_info| file_info.version_id = "other".to_string())),
        ("delete marker", Box::new(|file_info| file_info.deleted = true)),
        ("modification time", Box::new(|file_info| file_info.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0))),
        ("etag", Box::new(|file_info| drop(file_info.metadata.insert("etag".to_string(), "def".to_string())))),
        ("size", Box::new(|file_info| file_info.size = 31)),
        ("transition status", Box::new(|file_info| file_info.transition_status = String::new())),
        ("tier", Box::new(|file_info| file_info.transition_tier = "WARM".to_string())),
        ("remote name", Box::new(|file_info| file_info.transitioned_obj_name = "else".to_string())),
        ("remote version", Box::new(|file_info| file_info.transition_version_id = "else".to_string())),
        ("part count", Box::new(|file_info| drop(file_info.parts.pop()))),
        ("part number", Box::new(|file_info| file_info.parts[0].number = 7)),
        ("part size", Box::new(|file_info| file_info.parts[1].size = 21)),
        ("algorithm", Box::new(|file_info| file_info.erasure.algorithm = "other".to_string())),
        ("data blocks", Box::new(|file_info| file_info.erasure.data_blocks = 3)),
        ("parity blocks", Box::new(|file_info| file_info.erasure.parity_blocks = 1)),
        ("block size", Box::new(|file_info| file_info.erasure.block_size = 1 << 19)),
        ("distribution", Box::new(|file_info| file_info.erasure.distribution = vec![4, 3, 2, 1])),
    ];
    for (what, change) in changes {
        let mut changed = staged_version();
        change(&mut changed);
        assert!(!restore_same_content(&staged_version(), &changed), "{what} on the second read");
        assert!(!restore_same_content(&changed, &staged_version()), "{what} on the first read");
    }
}

#[test]
fn strict_unit_same_content_uses_an_empty_default_for_missing_etag() {
    let mut first = staged_version();
    first.metadata.remove("etag");
    let mut second = staged_version();
    second.metadata.insert("etag".to_string(), String::new());
    second.metadata.insert("x-amz-meta-note".to_string(), "updated without changing bytes".to_string());
    assert!(restore_same_content(&first, &second));
}

#[test]
fn a_delete_marker_or_an_untransitioned_first_read_is_never_the_same_content() {
    let mut marker = staged_version();
    marker.deleted = true;
    assert!(!restore_same_content(&marker, &marker));
    let mut hot = staged_version();
    hot.transition_status = String::new();
    assert!(!restore_same_content(&hot, &hot));
}

#[test]
fn a_distribution_must_name_every_slot_of_the_set_once() {
    assert!(distribution_covers(&[3, 1, 4, 2], 4));
    for invalid in [vec![1, 2, 3], vec![1, 2, 3, 3], vec![0, 1, 2, 3], vec![1, 2, 3, 5], vec![1, 2, 3, 4, 5]] {
        assert!(!distribution_covers(&invalid, 4), "{invalid:?}");
    }
}

#[test]
fn only_a_complete_transition_with_matching_parts_and_layout_can_be_staged() {
    assert!(check_stageable(&staged_version(), 4, "b", "o").is_ok());
    let changes: Vec<Box<dyn Fn(&mut FileInfo)>> = vec![
        Box::new(|file_info| file_info.transition_status = String::new()),
        Box::new(|file_info| file_info.parts.clear()),
        Box::new(|file_info| file_info.size = 31),
        Box::new(|file_info| file_info.erasure.distribution = vec![1, 2, 3]),
    ];
    for change in changes {
        let mut changed = staged_version();
        change(&mut changed);
        let error = check_stageable(&changed, 4, "b", "o").unwrap_err();
        assert!(s3lite_errkit::find::<_, InvalidObjectState>(&error).is_some(), "{error:#}");
    }
    assert!(check_stageable(&staged_version(), 6, "b", "o").is_err(), "a set of another size");
}

#[test]
fn the_restore_lock_of_a_version_is_named_by_bucket_object_and_version() {
    assert_eq!(restore_owner_resource("b", "dir/o", ""), "restore/b/dir/o/null");
    assert_eq!(restore_owner_resource("b", "o", VERSION), format!("restore/b/o/{VERSION}"));
}

#[test]
fn a_published_entry_holds_the_staged_data_and_a_completed_status_with_the_request_it_was_posted_with() {
    let state = staged(true);
    let entry = restore_published(&drive_entry(), &drive_entry(), &state, 2);
    assert_eq!(entry.data_dir, "new-data-dir");
    assert_eq!(entry.erasure.index, 3);
    assert_eq!(entry.metadata.get(xhttp::AMZ_RESTORE).cloned(), Some(completed_restore_obj(state.expiry).string()));
    assert_eq!(entry.metadata.get(xhttp::AMZ_RESTORE_EXPIRY_DAYS).map(String::as_str), Some("3"));
    assert_eq!(entry.metadata.get(xhttp::AMZ_RESTORE_REQUEST_DATE), Some(&state.date));
    assert_eq!(entry.metadata.get("x-amz-meta-kept").map(String::as_str), Some("yes"));
    assert!(!entry.metadata.contains_key(RESTORE_ATTEMPT_KEY) && !entry.metadata.contains_key(RESTORE_INLINE_KEY));
}

#[test]
fn a_direct_restore_keeps_the_request_fields_the_version_already_has() {
    let mut authoritative = drive_entry();
    authoritative.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), "9".to_string());
    let entry = restore_published(&drive_entry(), &authoritative, &staged(false), 0);
    assert_eq!(entry.metadata.get(xhttp::AMZ_RESTORE_EXPIRY_DAYS).map(String::as_str), Some("9"));
    assert!(!entry.metadata.contains_key(xhttp::AMZ_RESTORE_REQUEST_DATE));
}

#[test]
fn publication_discards_inline_bytes_and_old_shard_checksums() {
    let mut base = drive_entry();
    base.data = Some(vec![1, 2, 3]);
    base.erasure.checksums.push(ChecksumInfo {
        part_number: 1,
        hash: vec![4, 5, 6],
        ..Default::default()
    });
    let mut authoritative = staged_version();
    authoritative.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), "7".to_string());
    authoritative.metadata.insert(xhttp::AMZ_RESTORE_REQUEST_DATE.to_string(), "authoritative date".to_string());
    let state = staged(false);

    let published = restore_published(&base, &authoritative, &state, 1);
    assert!(published.data.is_none());
    assert!(published.erasure.checksums.is_empty());
    assert_eq!(published.data_dir, state.data_dir);
    assert_eq!(published.erasure.index, 2);
    assert_eq!(published.parts.iter().map(|part| (part.number, part.size)).collect::<Vec<_>>(), [(1, 10), (2, 20)]);
    assert_eq!(published.metadata[xhttp::AMZ_RESTORE_EXPIRY_DAYS], "7");
    assert_eq!(published.metadata[xhttp::AMZ_RESTORE_REQUEST_DATE], "authoritative date");

    let unrestored = restore_unrestored(&base, 1);
    assert!(unrestored.data.is_none());
    assert_eq!(unrestored.erasure.checksums[0].hash, [4, 5, 6]);
    assert_eq!(unrestored.data_dir, "old-data-dir");
    assert!(!unrestored.metadata.contains_key(xhttp::AMZ_RESTORE));
}

#[test]
fn the_entry_that_takes_a_publication_back_has_no_restore_fields_at_all() {
    let mut base = drive_entry();
    base.metadata.insert(xhttp::AMZ_RESTORE_EXPIRY_DAYS.to_string(), "3".to_string());
    let entry = restore_unrestored(&base, 1);
    assert_eq!(entry.erasure.index, 2);
    assert_eq!(entry.metadata.get("x-amz-meta-kept").map(String::as_str), Some("yes"));
    for key in RESTORE_FIELD_KEYS.iter().chain([&RESTORE_INLINE_KEY]) {
        assert!(!entry.metadata.contains_key(*key), "{key}");
    }
}

#[test]
fn the_revision_of_an_entry_changes_with_its_restore_status_and_not_with_a_copy() {
    let mut entry = drive_entry();
    entry.volume = "b".to_string();
    entry.name = "o".to_string();
    entry.data_dir = "6c1a2f64-8f6e-4bd2-9b1e-0c7a8d9e1f24".to_string();
    entry.mod_time = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let first = file_info_revision(&entry).unwrap();
    assert!(first == file_info_revision(&entry.clone()).unwrap());
    assert!(first != file_info_revision(&restore_unrestored(&entry, 0)).unwrap());
}

#[test]
fn a_drive_may_hold_what_the_commit_wrote_what_a_convergence_wrote_or_what_it_held_before() {
    let known = publication();
    assert!(matches!(known.known_entry(&revision_of("published"), 0), Ok(KnownEntry::Published)));
    assert!(matches!(known.known_entry(&revision_of("converged"), 1), Ok(KnownEntry::Converged)));
    assert!(matches!(known.known_entry(&revision_of("before-0"), 0), Ok(KnownEntry::Before)));
}

#[test]
fn a_drive_without_an_entry_before_may_hold_the_entry_of_another_drive_and_nothing_else() {
    let known = publication();
    assert!(matches!(known.known_entry(&revision_of("before-1"), 1), Ok(KnownEntry::Before)));
    for (marker, slot) in [("before-1", 0), ("stranger", 0), ("stranger", 1)] {
        let error = known.known_entry(&revision_of(marker), slot).err().expect("unknown entry");
        assert!(s3lite_errkit::has(&error, &RestoreError::RestoreSuperseded), "{marker} on slot {slot}");
    }
}

#[test]
fn a_converged_revision_can_match_the_revision_that_was_present_before() {
    let mut known = publication();
    let unchanged = revision_of("before-0");
    known.conv_keys.insert(unchanged.clone());
    assert!(matches!(known.known_entry(&unchanged, 0), Ok(KnownEntry::Converged)));
    assert!(matches!(known.known_entry(&unchanged, 1), Ok(KnownEntry::Converged)));
}

#[test]
fn an_entry_that_cannot_be_written_has_no_revision() {
    let mut entry = FileInfo::default();
    entry.volume = "bucket".to_string();
    entry.name = "object".to_string();
    entry.version_id = "not-a-version-id".to_string();
    assert!(file_info_revision(&entry).is_err());
}
