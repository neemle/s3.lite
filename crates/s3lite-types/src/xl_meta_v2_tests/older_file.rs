use s3lite_msgp as msgp;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::XlMetaV1Object;
use crate::cmd::xl_storage_format_v2::{
    OBJECT_TYPE, XL_FLAG_FREE_VERSION, XL_HEADER, XL_META_VERSION, XlMetaV2, XlMetaV2Version,
    check_xl2_v1,
};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, MARKER_VERSION, SECOND_DIR, SECOND_VERSION, encoded, file_around,
    ids, key, legacy_layout, legacy_object, legacy_payload, marker, meta_of, object, reload,
    request, stored_version, version_bytes,
};
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use crate::xl_meta_v2_tests::version_object::is;

#[test]
fn the_older_layouts_of_the_file_still_load() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), marker(MARKER_VERSION, 2_000)]);
    meta.data.replace(FIRST_VERSION, &[5, 5]);
    for minor in 0..=2u8 {
        let mut loaded = XlMetaV2::default();
        loaded.load(&legacy_layout(&meta, minor)).unwrap();
        assert_eq!(ids(&loaded), [MARKER_VERSION, FIRST_VERSION], "minor {minor}");
        assert_eq!(loaded.meta_v, 1);
        let wanted_data = if minor == 0 { None } else { Some([5u8, 5].as_slice()) };
        assert_eq!(loaded.data.find(FIRST_VERSION), wanted_data, "minor {minor}");
        // Written again, the file has the current layout.
        let (_, major, current_minor) = check_xl2_v1(&encoded(&loaded)).unwrap();
        assert_eq!((major, current_minor), (1, 3));
    }
}

#[test]
fn the_older_layouts_report_what_is_wrong_with_them() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.data.replace(FIRST_VERSION, &[5, 5]);
    let load = |buffer: &[u8]| XlMetaV2::default().load(buffer).unwrap_err();
    let payload = legacy_payload(&meta);
    let metadata_end = 8 + msgp::append_bytes(Vec::new(), &payload).len();

    let mut bad_crc = legacy_layout(&meta, 2);
    bad_crc[metadata_end + 2] ^= 0xff;
    assert!(is(&load(&bad_crc), &StorageError::FileCorrupt));

    let no_crc = legacy_layout(&meta, 2)[..metadata_end + 2].to_vec();
    assert!(load(&no_crc).to_string().contains("loading CRC"), "a cut checksum: {}", load(&no_crc));
    let cut_payload = legacy_layout(&meta, 1)[..metadata_end - 3].to_vec();
    assert!(load(&cut_payload).to_string().starts_with("xlMetaV2.Load version(1), bufLen("), "{}", load(&cut_payload));

    let mut other_major = legacy_layout(&meta, 1);
    other_major[4] = 0;
    assert_eq!(load(&other_major).to_string(), "unknown major metadata version");
    assert!(load(b"not an xl.meta at all").to_string().starts_with("xlMetaV2.Load xlMeta: unknown XLv2 header"));

    let mut with_garbage_data = legacy_layout(&meta, 1);
    with_garbage_data.truncate(metadata_end);
    with_garbage_data.extend_from_slice(&[9, 9, 9]);
    let mut loaded = XlMetaV2::default();
    loaded.load(&with_garbage_data).unwrap();
    assert!(loaded.data.is_empty());
}

fn legacy_file_with(minor: u8, payload: Vec<u8>) -> Vec<u8> {
    let mut buffer = XL_HEADER.to_vec();
    buffer.extend_from_slice(&[1, 0, minor, 0]);
    buffer.extend_from_slice(&payload);
    buffer
}

#[test]
fn the_versions_of_an_older_layout_are_checked() {
    let load = |payload: Vec<u8>| XlMetaV2::default().load(&legacy_file_with(0, payload));
    // A map of other fields only gives no versions.
    let mut other_fields = msgp::append_map_header(Vec::new(), 1);
    other_fields = msgp::append_string(other_fields, "Other");
    other_fields = msgp::append_uint(other_fields, 1);
    let mut loaded = XlMetaV2::default();
    loaded.load(&legacy_file_with(0, other_fields)).unwrap();
    assert!(loaded.versions.is_empty());

    assert!(load(vec![0xc0]).unwrap_err().to_string().contains("loadLegacy.ReadMapHeader"));
    let mut number_as_key = msgp::append_map_header(Vec::new(), 1);
    number_as_key.extend_from_slice(&[1, 1]);
    assert!(load(number_as_key).unwrap_err().to_string().contains("loadLegacy.ReadMapKey"));
    let mut cut_skip = msgp::append_map_header(Vec::new(), 1);
    cut_skip = msgp::append_string(cut_skip, "Other");
    cut_skip.push(0xde);
    assert!(load(cut_skip).unwrap_err().to_string().contains("loadLegacy.Skip"));

    let with_versions = |count: u32, versions: Vec<u8>| {
        let mut payload = msgp::append_map_header(Vec::new(), 1);
        payload = msgp::append_string(payload, "Versions");
        payload = msgp::append_array_header(payload, count);
        payload.extend_from_slice(&versions);
        payload
    };
    let mut no_array = msgp::append_map_header(Vec::new(), 1);
    no_array = msgp::append_string(no_array, "Versions");
    assert!(load(no_array).unwrap_err().to_string().contains("Versions"));
    let error = load(with_versions(1_000_000, Vec::new())).unwrap_err();
    assert!(error.to_string().contains("Versions"), "more versions than bytes: {error:#}");
    let error = load(with_versions(1, vec![0x90])).unwrap_err();
    assert!(error.to_string().contains("Versions"), "{error:#}");
}

#[test]
fn a_version_without_what_its_type_needs_is_a_corrupt_file_and_not_a_panic() {
    let mut version = msgp::append_map_header(Vec::new(), 1);
    version = msgp::append_string(version, "Type");
    version = msgp::append_uint8(version, OBJECT_TYPE.0);
    let mut payload = msgp::append_map_header(Vec::new(), 1);
    payload = msgp::append_string(payload, "Versions");
    payload = msgp::append_array_header(payload, 1);
    payload.extend_from_slice(&version);
    let error = XlMetaV2::default().load(&legacy_file_with(0, payload)).unwrap_err();
    assert!(is(&error, &StorageError::FileCorrupt), "{error:#}");
}

#[test]
fn an_xl_json_converts_to_a_single_legacy_version() {
    let json = serde_json::to_vec(&legacy_object()).unwrap();
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.data.replace(FIRST_VERSION, &[1]);
    meta.load_or_convert(&json).unwrap();
    assert_eq!(meta.versions.len(), 1, "the versions that were there are gone");
    assert!(meta.data.is_empty());
    assert_eq!(meta.meta_v, XL_META_VERSION);
    assert!(meta.to_file_info_for(&request("")).unwrap().xlv1);

    let error = XlMetaV2::default().load_or_convert(b"{ not json").unwrap_err();
    assert!(is(&error, &StorageError::FileCorrupt), "{error:#}");
    let invalid = serde_json::to_vec(&XlMetaV1Object { format: String::new(), ..legacy_object() }).unwrap();
    assert!(is(&XlMetaV2::default().load_or_convert(&invalid).unwrap_err(), &StorageError::FileCorrupt));
    // An xl.meta is loaded as it is.
    let current = encoded(&meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]));
    let mut loaded = XlMetaV2::default();
    loaded.load_or_convert(&current).unwrap();
    assert_eq!(ids(&loaded), [FIRST_VERSION]);
}
