use crate::cmd::xl_storage_format_v2::sys_meta::decode_versions;
use s3lite_msgp as msgp;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_utils::{
    FileInfoOpts, get_all_file_info_versions, get_file_info, get_file_info_versions,
};
use crate::cmd::xl_storage_format_v1::XlMetaV1Object;
use crate::cmd::xl_storage_format_v2::{LEGACY_TYPE, META_DATA_READ_DEFAULT, XL_HEADER_VERSION, XL_META_VERSION, XlMetaBuf, XlMetaV2, XlMetaV2Version, decode_xl_headers, read_xl_meta_no_data};
use crate::cmd::xl_storage_meta_prefix::XlMetaSettings;
use crate::internal::bucket::replication;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, FREE_VERSION_ID, Faulty, MARKER_VERSION, SECOND_DIR, SECOND_VERSION,
    encoded, file_around, indexed, legacy_layout, legacy_object, legacy_payload, marker, meta_of,
    object, request, transitioned, version_bytes,
};

fn is(error: &anyhow::Error, wanted: &StorageError) -> bool {
    s3lite_errkit::has(error, wanted)
}

/// `meta` with the encoded version at `index` replaced by bytes that decode to nothing.
fn damaged_at(meta: &XlMetaV2, index: usize) -> XlMetaV2 {
    let mut damaged = meta.clone();
    damaged.versions[index].meta = vec![0xc1];
    damaged
}

/// `meta` with the version at `index` replaced by a legacy object that is not valid (its header says what it said).
fn invalid_legacy_at(meta: &XlMetaV2, index: usize) -> XlMetaV2 {
    let mut broken = meta.clone();
    let invalid = XlMetaV1Object { version: "9".into(), ..legacy_object() };
    broken.versions[index].meta = XlMetaV2Version { type_: LEGACY_TYPE, object_v1: Some(Box::new(invalid)), ..Default::default() }.encode_msg(Vec::new());
    broken
}

fn limited(meta: XlMetaV2, max_versions: i64) -> XlMetaV2 {
    XlMetaV2 { settings: XlMetaSettings { max_versions, ..Default::default() }, ..meta }
}

fn deletion(version: &str) -> FileInfo {
    FileInfo { version_id: version.into(), mod_time: s3lite_time::Timestamp::from_secs_nanos(5_000, 0), ..Default::default() }
}

#[test]
fn a_file_with_a_wrong_checksum_fails_every_read_of_it() {
    let mut buffer = encoded(&meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]));
    buffer[20] ^= 0xff;
    assert!(is(&get_file_info(&buffer, "bucket", "object", "", FileInfoOpts::default()).unwrap_err(), &StorageError::FileCorrupt));
    assert!(is(&get_all_file_info_versions(&buffer, "bucket", "object", true).unwrap_err(), &StorageError::FileCorrupt));
    assert!(is(&get_file_info_versions(&buffer, "bucket", "object", false).unwrap_err(), &StorageError::FileCorrupt));
}

#[test]
fn a_version_that_does_not_decode_fails_the_listing_of_the_versions() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000)]);
    let damaged = damaged_at(&meta, 0);
    for buffer in [encoded(&damaged), legacy_layout(&damaged, 2)] {
        assert!(get_all_file_info_versions(&buffer, "bucket", "object", true).is_err());
    }
    let not_there = get_file_info(&legacy_layout(&meta, 2), "bucket", "object", MARKER_VERSION, FileInfoOpts::default()).unwrap_err();
    assert!(is(&not_there, &StorageError::FileVersionNotFound), "{not_there:#}");
}

/// The walk over the versions of `bytes` (the headers and what follows) with the callback answering `outcome`.
fn walk(bytes: &[u8], outcome: u8) -> anyhow::Result<()> {
    let (versions, _, _, rest) = decode_xl_headers(bytes)?;
    decode_versions(rest, versions, |_, _, _| match outcome {
        0 => Ok(()),
        1 => Err(anyhow::anyhow!("stop")),
        _ => Err(StorageError::DoneForNow.into()),
    })
}

#[test]
fn the_metadata_of_a_file_is_read_to_its_end_or_refused() {
    assert!(decode_xl_headers(&[]).is_err());
    assert!(decode_xl_headers(&[3]).is_err());
    assert!(decode_xl_headers(&[3, 3]).is_err());
    let mut with_count = msgp::append_uint(Vec::new(), 3);
    with_count = msgp::append_uint(with_count, 3);
    with_count = msgp::append_int(with_count, 1);
    let mut broken_header = with_count.clone();
    broken_header.extend_from_slice(&[0xc1; 4]);
    assert!(walk(&broken_header, 0).is_err(), "the header is no bin");
    let mut broken_meta = with_count;
    broken_meta = msgp::append_bytes(broken_meta, &[1, 2]);
    broken_meta.extend_from_slice(&[0xc1; 3]);
    assert!(walk(&broken_meta, 0).is_err(), "the metadata is no bin");
    // The callback decides: an error ends the walk and is returned, the sentinel ends it without one.
    let fine = [3, 3, 1, 0xc4, 0, 0xc4, 0, 0, 0, 0];
    assert!(walk(&fine, 0).is_ok());
    assert_eq!(walk(&fine, 1).unwrap_err().to_string(), "stop");
    assert!(walk(&fine, 2).is_ok());
}

#[test]
fn a_file_whose_version_header_does_not_decode_does_not_load() {
    let mut payload = msgp::append_uint(Vec::new(), XL_HEADER_VERSION as u64);
    payload = msgp::append_uint(payload, XL_META_VERSION as u64);
    payload = msgp::append_int(payload, 1);
    payload = msgp::append_bytes(payload, &[0xc1, 0xc1]);
    payload = msgp::append_bytes(payload, &[0xc0]);
    assert!(XlMetaV2::default().load(&file_around(&payload)).is_err());
}

#[test]
fn a_destination_that_is_large_enough_is_appended_to_without_a_copy() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut destination = Vec::with_capacity(100_000);
    destination.push(7);
    let written = meta.append_to(destination).unwrap();
    assert_eq!((written[0], &written[1..]), (7, encoded(&meta).as_slice()));
}

#[test]
fn reading_a_file_that_the_drive_fails_to_deliver_is_an_error() {
    let mut json = vec![b' '; 6000];
    json[0] = b'{';
    let mut drive = Faulty { data: &json, fail_after: META_DATA_READ_DEFAULT + 10, position: 0 };
    let error = read_xl_meta_no_data(&mut drive, json.len() as i64).unwrap_err();
    assert!(error.to_string().starts_with("readXLMetaNoData(readMore)"), "{error}");

    let mut first_layout = legacy_layout(&meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]), 0);
    first_layout.resize(6000, 0);
    let mut drive = Faulty { data: &first_layout, fail_after: META_DATA_READ_DEFAULT + 10, position: 0 };
    let error = read_xl_meta_no_data(&mut drive, first_layout.len() as i64).unwrap_err();
    assert!(error.to_string().starts_with("readXLMetaNoData(readMore)"), "{error}");
}

#[test]
fn a_cut_off_metadata_read_keeps_the_io_cause_that_failed_it() {
    // The first window of a file shorter than the size it was opened with: the io.ReadFull failure.
    let short = vec![b'X'; 10];
    let error = read_xl_meta_no_data(&mut &short[..], META_DATA_READ_DEFAULT as i64 + 100).unwrap_err();
    assert!(error.to_string().starts_with("readXLMetaNoData(io.ReadFull)"), "{error}");
    let cause = s3lite_errkit::find::<_, std::io::Error>(&error).expect("the io cause stays in the chain");
    assert_eq!(cause.kind(), std::io::ErrorKind::UnexpectedEof, "{cause}");
    assert!(s3lite_errkit::is_unexpected_eof(&error), "{error}");

    // readMore: the drive stops delivering in the middle of a large metadata.
    let mut large = legacy_layout(&meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]), 0);
    large.resize(6000, 0);
    let mut drive = Faulty { data: &large, fail_after: META_DATA_READ_DEFAULT + 10, position: 0 };
    let error = read_xl_meta_no_data(&mut drive, large.len() as i64).unwrap_err();
    assert!(error.to_string().starts_with("readXLMetaNoData(readMore)"), "{error}");
    let cause = s3lite_errkit::find::<_, std::io::Error>(&error).expect("the io cause stays in the chain");
    assert_eq!(cause.to_string(), "the drive failed", "{cause}");
}

#[test]
fn a_metadata_that_claims_more_than_the_file_holds_is_an_error_in_a_large_file_too() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let payload = legacy_payload(&meta);
    let header_length = msgp::append_bytes(Vec::new(), &payload).len() - payload.len();
    let mut file = legacy_layout(&meta, 1)[..8].to_vec();
    file.extend_from_slice(&[0xc6, 0, 3, 0, 0]);
    file.extend_from_slice(&legacy_layout(&meta, 1)[8 + header_length..]);
    file.resize(6000, 0);
    let error = read_xl_meta_no_data(&mut &file[..], file.len() as i64).unwrap_err();
    assert_eq!(error.to_string(), "unexpected end of file");
}

#[test]
fn a_version_that_does_not_decode_fails_the_edits_that_need_it() {
    let tiered = meta_of([transitioned(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let object_meta = damaged_at(&meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]), 0);
    let marker_meta = damaged_at(&meta_of([marker(MARKER_VERSION, 2_000)]), 0);
    let legacy_meta = {
        let mut legacy = XlMetaV2::default();
        legacy.add_legacy(legacy_object()).unwrap();
        damaged_at(&legacy, 0)
    };

    assert!(object_meta.find_version(version_bytes(FIRST_VERSION)).is_err());
    assert!(object_meta.find_version_str(FIRST_VERSION).is_err());
    assert!(object_meta.clone().update_object_version(FileInfo { version_id: FIRST_VERSION.into(), ..Default::default() }).is_err());
    assert!(object_meta.clone().delete_version(FileInfo { expire_restored: true, ..deletion(FIRST_VERSION) }).is_err());

    // A pending purge of an object or of a marker is recorded on the decoded version.
    let mut purge = deletion(FIRST_VERSION);
    purge.replication_state.version_purge_status_internal = replication::VERSION_PURGE_PENDING.0.clone();
    assert!(object_meta.clone().delete_version(purge).is_err());
    let mut marker_update = FileInfo { mark_deleted: true, ..deletion(MARKER_VERSION) };
    marker_update.deleted = true;
    assert!(marker_meta.clone().delete_version(marker_update).is_err());
    assert!(legacy_meta.clone().delete_version(deletion("")).is_err());

    let mut tiered_damaged = damaged_at(&tiered, 0);
    let mut tier_delete = FileInfo { transition_tier: "COLD".into(), ..deletion(FIRST_VERSION) };
    tier_delete.set_tier_free_version_id(FREE_VERSION_ID);
    assert!(tiered_damaged.delete_version(tier_delete).is_err());

    let mut free = XlMetaV2::default();
    free.add_version(object(FIRST_VERSION, FIRST_DIR, 1_000)).unwrap();
    let mut change = FileInfo { version_id: FIRST_VERSION.into(), ..Default::default() };
    change.set_tier_free_version_id(FREE_VERSION_ID);
    assert!(damaged_at(&free, 0).add_free_version(change).is_err());
}

#[test]
fn a_version_that_does_not_decode_fails_the_reads_of_it() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let damaged = damaged_at(&meta, 0);
    assert!(damaged.to_file_info_for(&request("")).is_err());
    assert!(damaged.list_versions("bucket", "object", true).is_err());
    assert!(damaged.clone().delete_version(deletion(FIRST_VERSION)).is_err(), "the delete reads the object it removes");

    let invalid = invalid_legacy_at(&meta, 0);
    assert!(is(&invalid.to_file_info_for(&request("")).unwrap_err(), &StorageError::FileCorrupt));
    assert!(is(&invalid.list_versions("bucket", "object", true).unwrap_err(), &StorageError::FileCorrupt));

    let (buffer, _) = indexed(&invalid);
    assert!(is(&buffer.to_file_info("bucket", "object", "", true).unwrap_err(), &StorageError::FileCorrupt));
    assert!(is(&buffer.list_versions("bucket", "object", true).unwrap_err(), &StorageError::FileCorrupt));
    assert!(XlMetaBuf(vec![1, 2, 3]).to_file_info("bucket", "object", "", true).is_err());
    assert!(XlMetaBuf(vec![1, 2, 3]).list_versions("bucket", "object", true).is_err());
}

#[test]
fn a_marker_that_cannot_be_added_fails_the_delete_that_needed_it() {
    // No room for any version.
    let mut full = limited(XlMetaV2::default(), 0);
    let error = full.delete_version(FileInfo { deleted: true, ..deletion(MARKER_VERSION) }).unwrap_err();
    assert!(is(&error, &StorageError::MaxVersionsExceeded), "{error:#}");

    let mut legacy = XlMetaV2::default();
    legacy.add_legacy(legacy_object()).unwrap();
    let mut legacy = limited(legacy, 0);
    let error = legacy.delete_version(FileInfo { deleted: true, ..deletion("") }).unwrap_err();
    assert!(is(&error, &StorageError::MaxVersionsExceeded), "{error:#}");

    // A marker that is removed and written again.
    let mut marker_meta = limited(meta_of([marker(MARKER_VERSION, 2_000)]), 0);
    let mut change = FileInfo { mark_deleted: true, ..deletion(MARKER_VERSION) };
    change.deleted = true;
    change.replication_state.replication_status_internal = replication::COMPLETED.0.clone();
    assert!(is(&marker_meta.delete_version(change).unwrap_err(), &StorageError::MaxVersionsExceeded));
    let mut null_marker = limited(meta_of([marker("", 2_000)]), 0);
    let mut complete = FileInfo { deleted: true, ..deletion("") };
    complete.replication_state.version_purge_status_internal = replication::VERSION_PURGE_COMPLETE.0.clone();
    assert!(is(&null_marker.delete_version(complete).unwrap_err(), &StorageError::MaxVersionsExceeded));

    // A tiered object removed: the free version and the marker cannot be added.
    let mut tiered = limited(meta_of([transitioned(FIRST_VERSION, FIRST_DIR, 1_000)]), 0);
    let mut tier_delete = FileInfo { transition_tier: "COLD".into(), ..deletion(FIRST_VERSION) };
    tier_delete.set_tier_free_version_id(FREE_VERSION_ID);
    assert!(is(&tiered.delete_version(tier_delete.clone()).unwrap_err(), &StorageError::MaxVersionsExceeded));
    let mut plain = limited(meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]), 0);
    let error = plain.delete_version(FileInfo { deleted: true, ..deletion(FIRST_VERSION) }).unwrap_err();
    assert!(is(&error, &StorageError::MaxVersionsExceeded), "{error:#}");
}
