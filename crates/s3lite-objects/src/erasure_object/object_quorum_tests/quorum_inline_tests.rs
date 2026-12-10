use super::*;

#[test]
fn a_drive_keeps_serving_when_its_metadata_has_the_layout_and_the_time_of_the_quorum() {
    let at = Timestamp::from_secs_nanos(100, 0);
    let mut other_layout = valid("obj", at);
    other_layout.erasure.algorithm = "other".to_string();
    let mut quorum = ObjectQuorum {
        file_info: valid("obj", at),
        online_meta: vec![valid("obj", at), FileInfo::default(), other_layout, valid("obj", Timestamp::from_secs_nanos(99, 0))],
        online_disks: vec![None; 4],
        mod_time: at,
        etag: String::new(),
    };
    assert_eq!(kept(&mut quorum), [true, false, false, false]);
}

#[test]
fn without_a_usable_time_the_etag_of_the_quorum_decides() {
    let with_etag = |etag: &str| {
        let mut info = valid("obj", Timestamp::default());
        info.metadata.insert("etag".to_string(), etag.to_string());
        info
    };
    // a quorum with no time and the etag of its metadata
    let mut quorum = ObjectQuorum { file_info: with_etag("e"), online_meta: vec![with_etag("e"), with_etag("e")], online_disks: vec![None; 2], mod_time: Timestamp::default(), etag: "e".to_string() };
    assert_eq!(kept(&mut quorum), [true, true]);
    // the etag of the quorum is not the one of its metadata, or there is none
    let mut quorum = ObjectQuorum { file_info: with_etag("e"), online_meta: vec![with_etag("e")], online_disks: vec![None; 1], mod_time: Timestamp::default(), etag: "other".to_string() };
    assert_eq!(kept(&mut quorum), [false]);
    let mut quorum = ObjectQuorum { file_info: with_etag("e"), online_meta: vec![with_etag("e")], online_disks: vec![None; 1], mod_time: Timestamp::default(), etag: String::new() };
    assert_eq!(kept(&mut quorum), [false]);
    // the same for the time that only stands for 'no time'
    let mut quorum = ObjectQuorum { file_info: with_etag("e"), online_meta: vec![with_etag("e")], online_disks: vec![None; 1], mod_time: *TIME_SENTINEL, etag: "e".to_string() };
    assert_eq!(kept(&mut quorum), [true]);
}

#[test]
fn raw_metadata_selects_the_version_that_has_quorum_and_reads_inline_bytes_on_request() {
    let agreed = stored_version(VERSION, 100, b"agreed");
    let unconfirmed = stored_version(NEW_VERSION, 200, b"new");
    let raws = vec![
        raw_meta([agreed.clone(), unconfirmed.clone()]),
        raw_meta([agreed.clone()]),
        raw_meta([agreed.clone()]),
        raw_meta([unconfirmed]),
        RawFileInfo {
            buf: Some(b"incomplete metadata write".to_vec()),
        },
    ];

    for read_data in [false, true] {
        let mut errs = vec![None, None, None, None, None];
        let files = pick_latest_quorum_files_info(&raws, &mut errs, ObjectRef::new("bkt", "obj"), read_data, false);
        assert_eq!(files.len(), raws.len());
        for result in &files[..3] {
            assert!(result.is_valid());
            assert_eq!(result.version_id, VERSION);
            assert_eq!(result.mod_time, agreed.mod_time);
            assert_eq!(result.size, agreed.size);
            assert_eq!(result.data.as_deref(), read_data.then_some(b"agreed".as_slice()));
        }
        assert!(errs[..3].iter().all(Option::is_none));
        assert!(!files[3].is_valid() && !files[4].is_valid());
        assert!(s3lite_errkit::has(
            errs[3].as_ref().unwrap(),
            &StorageError::FileVersionNotFound
        ));
        assert!(s3lite_errkit::has(
            errs[4].as_ref().unwrap(),
            &StorageError::FileCorrupt
        ));
    }
}

#[test]
fn null_versions_keep_their_inline_data_when_the_quorum_read_addresses_them() {
    let null = stored_version("", 100, b"null version");
    let raw = raw_meta([null.clone()]);
    let decoded = file_info_from_raw(&raw, "bkt", "obj", true, false).unwrap();
    assert!(decoded.version_id.is_empty());
    assert_eq!(decoded.data.as_deref(), Some(b"null version".as_slice()));

    let mut errs = vec![None, None];
    let files = pick_latest_quorum_files_info(
        &vec![raw.clone(), raw],
        &mut errs,
        ObjectRef::new("bkt", "obj"),
        true,
        false,
    );
    for file in files {
        assert!(file.is_valid());
        assert!(file.version_id.is_empty());
        assert_eq!(file.mod_time, null.mod_time);
        assert_eq!(file.data.as_deref(), Some(b"null version".as_slice()));
    }
    assert!(errs.iter().all(Option::is_none));
}

#[test]
fn a_lone_version_is_retryable_when_a_drive_is_offline_and_absent_when_all_drives_answer() {
    let raws = vec![
        raw_meta([stored_version(VERSION, 100, b"lonely")]),
        raw_meta([]),
        RawFileInfo::default(),
        RawFileInfo::default(),
    ];
    let mut partial = vec![
        None,
        None,
        Some(StorageError::FileNotFound.into()),
        Some(StorageError::DiskNotFound.into()),
    ];
    assert!(!all_drives_answered(&partial));
    let files = pick_latest_quorum_files_info(&raws, &mut partial, ObjectRef::new("bkt", "obj"), false, false);
    assert!(files.iter().all(|file| !file.is_valid()));
    assert!(s3lite_errkit::has(
        partial[0].as_ref().unwrap(),
        &ErasureError::ReadQuorum
    ));
    assert!(s3lite_errkit::has(
        partial[1].as_ref().unwrap(),
        &StorageError::FileNotFound
    ));
    assert!(s3lite_errkit::has(
        partial[3].as_ref().unwrap(),
        &StorageError::DiskNotFound
    ));

    let mut complete = vec![
        None,
        None,
        Some(StorageError::FileNotFound.into()),
        Some(StorageError::VolumeNotFound.into()),
    ];
    assert!(all_drives_answered(&complete));
    let files = pick_latest_quorum_files_info(&raws, &mut complete, ObjectRef::new("bkt", "obj"), false, false);
    assert!(files.iter().all(|file| !file.is_valid()));
    assert!(
        complete[..3]
            .iter()
            .all(|error| { s3lite_errkit::has(error.as_ref().unwrap(), &StorageError::FileNotFound) })
    );
    assert!(s3lite_errkit::has(
        complete[3].as_ref().unwrap(),
        &StorageError::VolumeNotFound
    ));
}

#[test]
fn quorum_outcome_finishes_for_inline_data_and_replaces_the_previous_outcome() {
    let mut outcome = QuorumOutcome::default();
    assert!(!outcome.is_complete());

    let mut with_flag = valid("obj", Timestamp::from_secs_nanos(100, 0));
    with_flag.set_inline_data();
    outcome.adopt(Ok(ObjectQuorum {
        file_info: with_flag,
        ..Default::default()
    }));
    assert!(outcome.is_complete(), "even an empty inline object needs no more reads");

    outcome.adopt(Err(ErasureError::ReadQuorum.into()));
    assert!(!outcome.is_complete());
    assert!(!outcome.quorum.file_info.is_valid());
    assert!(s3lite_errkit::has(
        outcome.error.as_ref().unwrap(),
        &ErasureError::ReadQuorum
    ));

    let data = stored_version(VERSION, 100, b"ready");
    assert!(
        !data.inline_data(),
        "a data-bearing response can precede the inline flag"
    );
    outcome.adopt(Ok(ObjectQuorum {
        file_info: data,
        ..Default::default()
    }));
    assert!(outcome.error.is_none());
    assert!(outcome.is_complete());
}
