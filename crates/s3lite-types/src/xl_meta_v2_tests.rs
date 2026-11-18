//! A whole xl.meta: versions added, found, listed, written and loaded back, in the current layout and in the older ones,
//! and what a damaged file does.
use crate::cmd::*;
use crate::xl_meta_fixtures_tests::*;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;

const SECOND: i64 = 1_000_000_000;

fn is(error: &anyhow::Error, wanted: &StorageError) -> bool {
    s3lite_errkit::has(error, wanted)
}

fn legacy_object_for_tests() -> XlMetaV1Object {
    XlMetaV1Object {
        version: "1.0.1".into(),
        format: "xl".into(),
        stat: StatInfo { size: 10, mod_time: Timestamp::from_secs_nanos(500, 0), ..Default::default() },
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            block_size: 1 << 20,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            checksums: Vec::new(),
        },
        parts: vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, ..Default::default() }],
        data_dir: "legacy".into(),
        ..Default::default()
    }
}

#[test]
fn versions_are_kept_newest_first_whatever_the_order_they_arrive_in() {
    let meta = meta_of([
        object(FIRST_VERSION, FIRST_DIR, 2_000),
        object(SECOND_VERSION, SECOND_DIR, 3_000),
        marker(MARKER_VERSION, 1_000),
    ]);
    assert_eq!(ids(&meta), [SECOND_VERSION, FIRST_VERSION, MARKER_VERSION]);
    assert_eq!(meta.latest_modtime().unix_nanos(), 3_000 * SECOND);
    assert_eq!(XlMetaV2::default().latest_modtime().unix_nanos(), Timestamp::default().unix_nanos());
}

#[test]
fn adding_a_version_that_exists_replaces_it() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), marker(MARKER_VERSION, 2_000)]);
    meta.add_version(object(FIRST_VERSION, SECOND_DIR, 3_000)).unwrap();
    assert_eq!(ids(&meta), [FIRST_VERSION, MARKER_VERSION], "replaced in place and moved to its new time");
    assert_eq!(meta.to_file_info_for(&request(FIRST_VERSION)).unwrap().data_dir, SECOND_DIR);
    // A delete marker is replaced by an object of the same id.
    meta.add_version(object(MARKER_VERSION, FIRST_DIR, 500)).unwrap();
    assert!(!meta.to_file_info_for(&request(MARKER_VERSION)).unwrap().deleted);
    assert_eq!(ids(&meta), [FIRST_VERSION, MARKER_VERSION]);
}

#[test]
fn a_version_that_cannot_be_stored_is_refused() {
    let mut meta = XlMetaV2::default();
    let mut bad_id = object("not-a-uuid", FIRST_DIR, 1_000);
    assert!(meta.add_version(bad_id.clone()).is_err());
    bad_id.version_id = FIRST_VERSION.into();
    bad_id.data_dir = "not-a-uuid".into();
    assert!(meta.add_version(bad_id).is_err(), "the data directory is a uuid too");
    let mut no_blocks = object("", FIRST_DIR, 1_000);
    no_blocks.erasure.data_blocks = 0;
    no_blocks.erasure.parity_blocks = 0;
    let error = meta.add_version(no_blocks).unwrap_err();
    assert_eq!(error.to_string(), "internal error: invalid version entry generated");
    let mut negative = object("", FIRST_DIR, 1_000);
    negative.parts[0].size = -1;
    let error = meta.add_version(negative).unwrap_err();
    assert!(is(&error, &StorageError::FileCorrupt), "{error:#}");
    assert!(meta.versions.is_empty());
}

#[test]
fn a_legacy_object_from_before_1970_is_added_at_the_end() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut legacy = legacy_object_for_tests();
    legacy.stat.mod_time = Timestamp::from_secs_nanos(-100, 0);
    meta.add_legacy(legacy).unwrap();
    assert_eq!(ids(&meta), [FIRST_VERSION, "null"]);
}

#[test]
fn a_legacy_object_is_added_once_as_the_null_version() {
    let mut meta = XlMetaV2::default();
    meta.add_legacy(legacy_object_for_tests()).unwrap();
    let file_info = meta.to_file_info_for(&request("")).unwrap();
    assert!(file_info.xlv1);
    assert_eq!(file_info.version_id, "null");
    let broken = XlMetaV1Object { format: String::new(), ..legacy_object_for_tests() };
    let error = XlMetaV2::default().add_legacy(broken).unwrap_err();
    assert!(is(&error, &StorageError::FileCorrupt), "{error:#}");

    // Adding the null version over it makes an ordinary object of it.
    meta.add_version(object("", FIRST_DIR, 2_000)).unwrap();
    assert_eq!(meta.versions.len(), 1);
    assert!(!meta.to_file_info_for(&request("")).unwrap().xlv1);
}

#[test]
fn the_version_of_a_request_is_found_by_id_or_as_the_latest() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000), object("", FIRST_DIR, 500)]);
    let latest = meta.to_file_info_for(&request("")).unwrap();
    assert_eq!((latest.version_id.as_str(), latest.is_latest, latest.num_versions), (SECOND_VERSION, true, 3));
    assert_eq!(latest.successor_mod_time.unix_nanos(), Timestamp::default().unix_nanos());

    let older = meta.to_file_info_for(&request(FIRST_VERSION)).unwrap();
    assert!(!older.is_latest);
    assert_eq!(older.successor_mod_time.unix_nanos(), 2_000 * SECOND);

    let null = meta.to_file_info_for(&request("null")).unwrap();
    assert_eq!(null.version_id, "");

    let error = meta.to_file_info_for(&request(MARKER_VERSION)).unwrap_err();
    assert!(is(&error, &StorageError::FileVersionNotFound), "{error:#}");
    let error = meta.to_file_info_for(&request("not-a-uuid")).unwrap_err();
    assert!(is(&error, &StorageError::FileVersionNotFound), "{error:#}");
    let error = XlMetaV2::default().to_file_info_for(&request("")).unwrap_err();
    assert!(is(&error, &StorageError::FileNotFound), "{error:#}");
}

#[test]
fn a_find_by_text_takes_null_for_the_unversioned_object() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object("", SECOND_DIR, 500)]);
    let (index, found) = meta.find_version_str("null").unwrap();
    assert_eq!((index, found.get_data_dir().as_str()), (1, SECOND_DIR));
    let (index, _) = meta.find_version_str("").unwrap();
    assert_eq!(index, 1);
    let (index, found) = meta.find_version_str(FIRST_VERSION).unwrap();
    assert_eq!((index, found.get_data_dir().as_str()), (0, FIRST_DIR));
    assert!(is(&meta.find_version_str(SECOND_VERSION).unwrap_err(), &StorageError::FileVersionNotFound));
    assert!(is(&meta.find_version_str("not-a-uuid").unwrap_err(), &StorageError::FileVersionNotFound));
    assert!(is(&meta.get_idx(-1).unwrap_err(), &StorageError::FileNotFound));
    assert!(is(&meta.get_idx(2).unwrap_err(), &StorageError::FileNotFound));
}

#[test]
fn the_versions_of_an_object_link_to_their_successors() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000), marker(MARKER_VERSION, 3_000)]);
    let versions = meta.list_versions("bucket", "object", true).unwrap();
    assert_eq!(versions.iter().map(|file_info| file_info.version_id.as_str()).collect::<Vec<_>>(), [MARKER_VERSION, SECOND_VERSION, FIRST_VERSION]);
    assert!(versions[0].is_latest && versions[0].deleted && !versions[1].is_latest);
    assert_eq!(versions[2].successor_mod_time.unix_nanos(), 2_000 * SECOND);
    assert!(versions.iter().all(|file_info| file_info.num_versions == 3));
    assert!(XlMetaV2::default().list_versions("bucket", "object", true).unwrap().is_empty());
}

#[test]
fn the_latest_delete_marker_is_found_past_the_free_versions() {
    assert!(XlMetaV2::default().is_latest_delete_marker(), "no versions is a deleted object");
    assert!(meta_of([marker(MARKER_VERSION, 2_000), object(FIRST_VERSION, FIRST_DIR, 1_000)]).is_latest_delete_marker());
    assert!(!meta_of([object(FIRST_VERSION, FIRST_DIR, 2_000), marker(MARKER_VERSION, 1_000)]).is_latest_delete_marker());
    let mut only_free = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    only_free.versions[0].header.flags = XL_FLAG_FREE_VERSION;
    assert!(only_free.is_latest_delete_marker(), "only free versions");
    let mut free_first = meta_of([object(FIRST_VERSION, FIRST_DIR, 2_000), object(SECOND_VERSION, SECOND_DIR, 1_000)]);
    free_first.versions[0].header.flags = XL_FLAG_FREE_VERSION;
    assert!(!free_first.is_latest_delete_marker(), "the next version is an object");
}

#[test]
fn a_replaced_version_moves_when_its_time_changes() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000)]);
    let mut changed = stored_version(&meta, 1);
    changed.object_v2.as_mut().unwrap().mod_time = 3_000 * SECOND;
    assert_eq!(changed.get_version_id(), version_bytes(FIRST_VERSION));
    meta.set_idx(1, changed).unwrap();
    assert_eq!(ids(&meta), [FIRST_VERSION, SECOND_VERSION]);
    let same_place = stored_version(&meta, 0);
    meta.set_idx(0, same_place).unwrap();
    assert_eq!(ids(&meta), [FIRST_VERSION, SECOND_VERSION]);
    assert!(is(&meta.set_idx(5, XlMetaV2Version::default()).unwrap_err(), &StorageError::FileNotFound));
    assert!(is(&meta.set_idx(-1, XlMetaV2Version::default()).unwrap_err(), &StorageError::FileNotFound));
}

#[test]
fn a_version_is_stored_in_the_configured_prefix_and_read_in_the_logical_one() {
    let mut meta = XlMetaV2::with_prefix(MetaPrefix::Upstream);
    let mut file_info = object(FIRST_VERSION, FIRST_DIR, 1_000);
    file_info.metadata.insert(key("custom"), "v".to_string());
    meta.add_version(file_info).unwrap();
    assert!(meta.versions[0].meta.windows(6).any(|window| window == b"minio-"), "stored with the upstream prefix");
    let read = meta.to_file_info_for(&request("")).unwrap();
    assert_eq!(read.metadata.get(&key("custom")).map(String::as_str), Some("v"), "read with the logical prefix");
}

#[test]
fn a_written_file_loads_back_with_its_inline_data() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut inline = object(SECOND_VERSION, SECOND_DIR, 2_000);
    inline.data = Some(vec![1, 2, 3]);
    inline.size = 3;
    meta.add_version(inline).unwrap();
    let loaded = reload(&meta);
    assert_eq!(ids(&loaded), [SECOND_VERSION, FIRST_VERSION]);
    assert_eq!(loaded.data.find(SECOND_VERSION), Some([1u8, 2, 3].as_slice()));
    assert_eq!(loaded.meta_v, XL_META_VERSION);
    assert_eq!(encoded(&loaded), encoded(&meta), "the load keeps what was written");
}

#[test]
fn a_destination_with_content_receives_the_file_after_it() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let appended = meta.append_to(vec![9, 9, 9]).unwrap();
    assert_eq!(&appended[..3], [9, 9, 9]);
    assert_eq!(&appended[3..], encoded(&meta).as_slice());
}

#[test]
fn corrupt_inline_data_is_not_written() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.data = XlMetaInlineData(vec![9, 9]);
    let error = meta.append_to(Vec::new()).unwrap_err();
    assert!(error.to_string().contains("unknown version"), "{error:#}");
}

fn file_around(payload: &[u8]) -> Vec<u8> {
    let mut file = XL_HEADER.to_vec();
    file.extend_from_slice(&XL_VERSION_CURRENT[..]);
    file = msgp::append_bytes(file, payload);
    msgp::append_uint32(file, xxhash_rust::xxh64::xxh64(payload, 0) as u32)
}

fn counts(header_version: u8, meta_version: u8, versions: i64) -> Vec<u8> {
    let mut payload = msgp::append_uint(Vec::new(), header_version as u64);
    payload = msgp::append_uint(payload, meta_version as u64);
    file_around(&msgp::append_int(payload, versions))
}

#[test]
fn a_file_with_a_bad_count_or_a_bad_version_does_not_load() {
    let load = |buffer: Vec<u8>| XlMetaV2::default().load(&buffer).unwrap_err();
    assert_eq!(load(counts(4, 3, 0)).to_string(), "decodeXLHeaders: Unknown xl header version 4");
    assert_eq!(load(counts(3, 4, 0)).to_string(), "decodeXLHeaders: Unknown xl meta version 4");
    assert_eq!(load(counts(3, 3, -1)).to_string(), "decodeXLHeaders: Negative version count -1");
    assert!(is(&load(counts(3, 3, 5)), &StorageError::FileCorrupt), "more versions than bytes");
    XlMetaV2::default().load(&counts(3, 3, 0)).unwrap();
    assert!(!load(file_around(&[])).to_string().is_empty(), "no versions header at all");
}

#[test]
fn a_file_with_a_wrong_checksum_is_corrupt() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut buffer = encoded(&meta);
    buffer[20] ^= 0xff;
    let error = XlMetaV2::default().load(&buffer).unwrap_err();
    assert!(is(&error, &StorageError::FileCorrupt), "{error:#}");

    let mut truncated = encoded(&meta);
    let length = u32::from_be_bytes([truncated[9], truncated[10], truncated[11], truncated[12]]) as usize;
    truncated.truncate(13 + length + 2);
    assert!(XlMetaV2::default().load(&truncated).is_err(), "a cut checksum");
    truncated.truncate(13 + length - 1);
    assert!(XlMetaV2::default().load(&truncated).is_err(), "cut metadata");
}

#[test]
fn damaged_inline_data_is_repaired_on_load() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut buffer = encoded(&meta);
    buffer.extend_from_slice(&[7, 7, 7]);
    let mut loaded = XlMetaV2::default();
    loaded.load(&buffer).unwrap();
    assert!(loaded.data.is_empty(), "what cannot be read is dropped");
    assert_eq!(ids(&loaded), [FIRST_VERSION]);
}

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
    let json = serde_json::to_vec(&legacy_object_for_tests()).unwrap();
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.data.replace(FIRST_VERSION, &[1]);
    meta.load_or_convert(&json).unwrap();
    assert_eq!(meta.versions.len(), 1, "the versions that were there are gone");
    assert!(meta.data.is_empty());
    assert_eq!(meta.meta_v, XL_META_VERSION);
    assert!(meta.to_file_info_for(&request("")).unwrap().xlv1);

    let error = XlMetaV2::default().load_or_convert(b"{ not json").unwrap_err();
    assert!(is(&error, &StorageError::FileCorrupt), "{error:#}");
    let invalid = serde_json::to_vec(&XlMetaV1Object { format: String::new(), ..legacy_object_for_tests() }).unwrap();
    assert!(is(&XlMetaV2::default().load_or_convert(&invalid).unwrap_err(), &StorageError::FileCorrupt));
    // An xl.meta is loaded as it is.
    let current = encoded(&meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]));
    let mut loaded = XlMetaV2::default();
    loaded.load_or_convert(&current).unwrap();
    assert_eq!(ids(&loaded), [FIRST_VERSION]);
}
