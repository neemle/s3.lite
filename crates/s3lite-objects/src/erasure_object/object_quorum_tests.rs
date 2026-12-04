//! How stored versions reach read quorum and which drives, data and byte windows can serve the read.
use super::info_version::{file_info_from_raw, pick_latest_quorum_files_info, should_check_for_dangling};
use super::object_quorum::ObjectQuorum;
use super::quorum_outcome::QuorumOutcome;
use super::read_window::ReadWindow;
use crate::prelude::SysDirs;
use crate::*;
use s3lite_ports::ports::object::ObjectRef;
use s3lite_time::Timestamp;

fn valid(object: &str, mod_time: Timestamp) -> FileInfo {
    let mut info = new_file_info(object, 2, 2);
    info.volume = "bkt".to_string();
    info.name = object.to_string();
    info.erasure.index = 1;
    info.mod_time = mod_time;
    info
}

fn kept(quorum: &mut ObjectQuorum) -> Vec<bool> {
    quorum.discard_inconsistent();
    quorum.online_meta.iter().map(|meta| meta.is_valid()).collect()
}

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

const VERSION: &str = "11111111-1111-4111-8111-111111111111";
const NEW_VERSION: &str = "22222222-2222-4222-8222-222222222222";

fn stored_version(version: &str, seconds: i64, data: &[u8]) -> FileInfo {
    let mut info = valid("obj", Timestamp::from_secs_nanos(seconds, 0));
    info.version_id = version.into();
    info.data_dir = "33333333-3333-4333-8333-333333333333".into();
    info.size = data.len() as i64;
    info.parts = vec![ObjectPartInfo {
        number: 1,
        size: info.size,
        actual_size: info.size,
        ..Default::default()
    }];
    info.data = Some(data.to_vec());
    info
}

fn raw_meta(versions: impl IntoIterator<Item = FileInfo>) -> RawFileInfo {
    let mut metadata = XlMetaV2::default();
    for version in versions {
        metadata.add_version(version).unwrap();
    }
    RawFileInfo {
        buf: Some(metadata.append_to(Vec::new()).unwrap()),
    }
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
    use super::put_object::PutObject;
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
    use super::delete_version::absent_error;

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
