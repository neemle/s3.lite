use super::*;

#[test]
fn only_the_final_part_can_be_small_and_its_etag_still_has_to_match() {
    let set = memory_set();
    let parts = [
        CompletePart {
            part_number: 1,
            e_tag: format!("\"{TAG_FIRST}\""),
            ..Default::default()
        },
        CompletePart {
            part_number: 2,
            e_tag: TAG_LAST.into(),
            ..Default::default()
        },
    ];
    let upload = CompleteUpload {
        set: &set,
        upload: UploadRef::new("photos", "report", "fixed-upload"),
        parts: &parts,
        options: ObjectOptions::default(),
    };
    let minimum = 5 * 1024 * 1024;
    let actual = [
        ObjectPartInfo {
            number: 1,
            size: minimum + 12,
            actual_size: minimum,
            e_tag: TAG_FIRST.into(),
            ..Default::default()
        },
        ObjectPartInfo {
            number: 2,
            size: 4,
            actual_size: 3,
            e_tag: TAG_LAST.into(),
            index: vec![10],
            ..Default::default()
        },
    ];
    let plaintext = UploadEncryption {
        object_key: Vec::new(),
        is_sse_s3: false,
    };
    let mut checksum = CompletionChecksum::start("photos", &FileInfo::default(), &upload.options).unwrap();
    let mut metadata = FileInfo::default();
    upload.record_stored_parts(&mut metadata, &actual).unwrap();
    assert_eq!(metadata.parts[1].e_tag, TAG_LAST);
    let (kept, totals) = upload.validate_parts(&actual, &mut checksum, &plaintext).unwrap();
    assert_eq!(kept.iter().map(|part| part.number).collect::<Vec<_>>(), [1, 2]);
    assert_eq!((totals.size, totals.actual_size), (minimum + 16, minimum + 3));
    assert_eq!(kept[1].index, [10]);

    let short = ObjectPartInfo {
        actual_size: minimum - 1,
        ..actual[0].clone()
    };
    let err = CompleteUpload::validate_part(&parts[0], &short, false, &mut checksum, &plaintext).unwrap_err();
    let size = err.downcast_ref::<PartTooSmall>().unwrap();
    assert_eq!(
        (size.part_number, size.part_size, size.part_e_tag.as_str()),
        (1, minimum - 1, TAG_FIRST)
    );
    let wrong = CompletePart {
        e_tag: TAG_FIRST.into(),
        ..parts[1].clone()
    };
    let err = CompleteUpload::validate_part(&wrong, &actual[1], true, &mut checksum, &plaintext).unwrap_err();
    let invalid = err.downcast_ref::<InvalidPart>().unwrap();
    assert_eq!(
        (
            invalid.part_number,
            invalid.exp_e_tag.as_str(),
            invalid.got_e_tag.as_str()
        ),
        (2, TAG_LAST, TAG_FIRST)
    );
}

#[test]
fn seal_records_final_metadata_and_cleans_only_skipped_part_bodies() {
    let set = memory_set();
    let parts = [
        CompletePart {
            part_number: 1,
            e_tag: TAG_FIRST.into(),
            ..Default::default()
        },
        CompletePart {
            part_number: 3,
            e_tag: TAG_LAST.into(),
            ..Default::default()
        },
    ];
    let modified = Timestamp::from_secs_nanos(1_700_000_000, 23);
    let options = ObjectOptions {
        m_time: modified,
        version_suspended: true,
        ..Default::default()
    };
    let upload = CompleteUpload {
        set: &set,
        upload: UploadRef::new("photos", "report", "fixed-upload"),
        parts: &parts,
        options,
    };
    let mut final_info = upload_metadata("SHA256", "COMPOSITE");
    final_info
        .metadata
        .insert(MULTIPART_META_BUCKET.into(), "photos".into());
    final_info
        .metadata
        .insert(MULTIPART_META_OBJECT.into(), "report".into());
    final_info.metadata.insert("content-type".into(), "text/plain".into());
    final_info.parts = [1, 3]
        .map(|number| ObjectPartInfo {
            number,
            ..Default::default()
        })
        .to_vec();
    final_info.checksum = Some(vec![11, 12]);
    upload.seal_metadata(
        &mut final_info,
        &PartTotals {
            size: 101,
            actual_size: 92,
        },
    );
    assert_eq!((final_info.size, final_info.mod_time), (101, modified));
    assert_eq!(final_info.metadata["etag"], "4c8e93283780e078db9e0c6b9b3f8043-2");
    assert_eq!(
        final_info.metadata[&format!("{RESERVED_METADATA_PREFIX}actual-size")],
        "92"
    );
    assert_eq!(final_info.metadata["content-type"], "text/plain");
    for key in [
        hash::SRV_MULTIPART_CHECKSUM,
        hash::SRV_MULTIPART_CHECKSUM_TYPE,
        MULTIPART_META_BUCKET,
        MULTIPART_META_OBJECT,
    ] {
        assert!(!final_info.metadata.contains_key(key));
    }

    let current = FileInfo {
        data_dir: "data".into(),
        parts: [1, 2, 3]
            .map(|number| ObjectPartInfo {
                number,
                ..Default::default()
            })
            .to_vec(),
        ..Default::default()
    };
    assert_eq!(
        CompleteUpload::part_paths_to_clean("upload/fixed", &current, &final_info),
        [
            "upload/fixed/data/part.1.meta",
            "upload/fixed/data/part.2.meta",
            "upload/fixed/data/part.2",
            "upload/fixed/data/part.3.meta",
        ]
    );

    let mut drive = new_file_info("report", 2, 2);
    drive.erasure.index = 2;
    let mut stored = StoredUpload {
        file_info: final_info.clone(),
        parts_metadata: vec![drive.clone(), FileInfo::default()],
        online_disks: Vec::new(),
        upload_id_path: "upload/fixed".into(),
        write_quorum: 3,
        read_quorum: 2,
    };
    upload.share_metadata(&mut stored);
    let published = &stored.parts_metadata[0];
    assert_eq!(published.erasure.index, drive.erasure.index);
    assert_eq!(
        (published.size, published.mod_time, published.versioned),
        (101, modified, true)
    );
    assert_eq!(published.metadata, final_info.metadata);
    assert_eq!(published.checksum, Some(vec![11, 12]));
    assert_eq!(
        published.parts.iter().map(|part| part.number).collect::<Vec<_>>(),
        [1, 3]
    );
    assert!(stored.parts_metadata[1].metadata.is_empty());
}
#[test]
fn recorded_part_must_match_the_part_named_by_the_request() {
    let set = memory_set();
    let requested = [CompletePart { part_number: 7, ..Default::default() }];
    let upload = CompleteUpload {
        set: &set,
        upload: UploadRef::new("photos", "report", "fixed-upload"),
        parts: &requested,
        options: ObjectOptions::default(),
    };
    let mut file = FileInfo::default();
    let missing = ObjectPartInfo { number: 7, error: "file not found".into(), ..Default::default() };
    let absent = upload.record_stored_parts(&mut file, &[missing]).unwrap_err();
    assert_eq!(absent.downcast_ref::<InvalidPart>().unwrap().part_number, 7);
    let misplaced = stored_part(8, 3, "CRC32", CRC_FIRST);
    let corrupted = upload.record_stored_parts(&mut file, &[misplaced]).unwrap_err();
    assert_eq!(corrupted.downcast_ref::<InvalidPart>().unwrap().part_number, 8);
    assert!(file.parts.is_empty());
}
