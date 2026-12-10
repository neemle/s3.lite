use super::*;

#[test]
fn range_planning_keeps_offsets_across_part_boundaries_and_rejects_ranges_past_the_object() {
    let file = FileInfo {
        size: 8,
        parts: vec![
            ObjectPartInfo {
                number: 1,
                size: 3,
                ..Default::default()
            },
            ObjectPartInfo {
                number: 2,
                size: 5,
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let open = ReadWindow {
        start_offset: 2,
        length: -1,
    }
    .resolve(&file)
    .unwrap();
    assert_eq!(open.length, 6);
    assert_eq!(open.end_offset(), 7);
    assert_eq!(open.part_at(&file, 2).unwrap(), (0, 2));
    assert_eq!(open.part_at(&file, 3).unwrap(), (1, 0));
    assert_eq!(open.part_at(&file, open.end_offset()).unwrap(), (1, 4));
    let past_end = open.part_at(&file, 8).err().unwrap();
    let range = past_end.downcast_ref::<InvalidRange>().unwrap();
    assert_eq!((range.offset_begin, range.offset_end, range.resource_size), (2, 6, 8), "an offset with no part behind it is the window that has no part");

    let eof = ReadWindow {
        start_offset: 8,
        length: 0,
    }
    .resolve(&file)
    .unwrap();
    assert_eq!(eof.end_offset(), 8);
    for (start_offset, length) in [(9, 0), (7, 2)] {
        let error = ReadWindow { start_offset, length }.resolve(&file).err().unwrap();
        let range = error.downcast_ref::<InvalidRange>().unwrap();
        assert_eq!(
            (range.offset_begin, range.offset_end, range.resource_size),
            (start_offset, length, 8)
        );
    }
}

#[test]
fn dangling_checks_require_missing_metadata_or_quorum_loss_outside_the_system_volume() {
    let dirs = SysDirs::standard();
    let quorum = ErasureError::ReadQuorum.into();
    assert!(!should_check_for_dangling(&quorum, &vec![None], dirs.meta(), &dirs));
    assert!(should_check_for_dangling(&quorum, &vec![None], "bkt", &dirs));
    for absence in [StorageError::FileNotFound, StorageError::FileVersionNotFound] {
        let error = absence.into();
        let missing = Some(StorageError::FileNotFound.into());
        assert!(should_check_for_dangling(&error, &vec![missing, None], "bkt", &dirs));
        assert!(!should_check_for_dangling(
            &error,
            &vec![Some(StorageError::FileNotFound.into())],
            "bkt",
            &dirs
        ));
    }
    let fault = StorageError::DiskNotFound.into();
    assert!(!should_check_for_dangling(&fault, &vec![None], "bkt", &dirs));
}

#[tokio::test]
async fn the_buffered_source_of_a_large_upload_can_stream_its_prefix_before_the_body_is_consumed() {
    use super::super::put_object::PutObject;
    use crate::internal::hash;
    use s3lite_ctx::Ctx;
    use s3lite_types::reloc::readers::new_put_obj_reader;
    use std::io::Read;
    use std::sync::Arc;
    use tokio::io::AsyncReadExt;

    let repeated = std::io::repeat(b'r').take(BIG_FILE_THRESHOLD as u64);
    let hash_reader = hash::new_reader(
        &Ctx::background(),
        Box::new(hash::PlainReader(Box::new(repeated))),
        hash::Options { size: BIG_FILE_THRESHOLD, actual_size: BIG_FILE_THRESHOLD, ..Default::default() },
    ).unwrap();
    let upload = new_put_obj_reader(Arc::new(hash_reader));
    let block_size = new_file_info("report.csv", 2, 2).erasure.block_size;
    let mut source = PutObject::encoding_source(&upload, upload.size(), block_size);
    let mut prefix = [0u8; 16];
    source.read_exact(&mut prefix).await.unwrap();
    assert_eq!(prefix, *b"rrrrrrrrrrrrrrrr");
}

#[test]
fn an_object_is_absent_as_a_version_only_when_a_version_was_addressed() {
    use super::super::delete_version::absent_error;

    let unaddressed = absent_error("");
    assert!(s3lite_errkit::has(&unaddressed, &StorageError::FileNotFound), "the object itself is gone: {unaddressed}");
    let addressed = absent_error("11111111-1111-4111-8111-111111111111");
    assert!(s3lite_errkit::has(&addressed, &StorageError::FileVersionNotFound), "only that version is gone: {addressed}");
}

#[test]
fn a_legacy_version_whose_v1_body_is_not_sane_corrupts_the_lookup_rather_than_making_it_retryable() {
    // A version migrated from xl.meta v1 keeps its body in the payload of the version. The header
    // announces LEGACY_TYPE, so the body must be a sane v1 object: an empty one is not.
    let mut metadata = XlMetaV2::default();
    metadata.add_version(stored_version(VERSION, 100, b"legacy body")).unwrap();
    let legacy_body = XlMetaV2Version {
        type_: LEGACY_TYPE,
        object_v1: Some(Box::new(XlMetaV1Object::default())),
        ..Default::default()
    };
    metadata.versions[0].header.type_ = LEGACY_TYPE;
    metadata.versions[0].meta = legacy_body.encode_msg(Vec::new());
    let broken = RawFileInfo {
        buf: Some(metadata.append_to(Vec::new()).unwrap()),
    };

    // A drive is offline here, so a version missing from quorum would be retryable. A version that
    // is in quorum but cannot be read is not: the lookup error reaches every drive that answered
    // nothing, as it is, and no drive is left with a retry marker.
    let mut errs = vec![None, Some(StorageError::DiskNotFound.into())];
    let files = pick_latest_quorum_files_info(&vec![broken.clone(), RawFileInfo::default()], &mut errs, ObjectRef::new("bkt", "obj"), false, false);
    assert!(files.iter().all(|file| !file.is_valid()), "no drive gets a FileInfo of a version it cannot read: {files:?}");
    assert!(s3lite_errkit::has(errs[0].as_ref().unwrap(), &StorageError::FileCorrupt), "the unreadable body is reported as corrupt: {:#}", errs[0].as_ref().unwrap());
    assert!(
        !s3lite_errkit::has(errs[0].as_ref().unwrap(), &ErasureError::ReadQuorum),
        "a corrupt version is not a retry: {:#}",
        errs[0].as_ref().unwrap()
    );
    assert!(s3lite_errkit::has(errs[1].as_ref().unwrap(), &StorageError::DiskNotFound), "the offline drive keeps its own answer: {:#}", errs[1].as_ref().unwrap());
}
