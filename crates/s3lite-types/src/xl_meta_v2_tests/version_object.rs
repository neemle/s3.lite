use s3lite_msgp as msgp;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_v1::XlMetaV1Object;
use crate::cmd::xl_storage_format_v2::{XL_FLAG_FREE_VERSION, XL_META_VERSION, XlMetaV2, XlMetaV2Version};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::cmd::xl_storage_meta_prefix::XlMetaSettings;
use crate::xl_meta_fixtures_tests::{FIRST_DIR, FIRST_VERSION, MARKER_VERSION, SECOND_DIR, SECOND_VERSION, encoded, file_around, ids, key, legacy_object, marker, meta_of, object, reload, request, stored_version, version_bytes};
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_time::Timestamp;
use crate::xl_meta_v2_tests::constants::SECOND;

pub(super) fn is(error: &anyhow::Error, wanted: &StorageError) -> bool {
    s3lite_errkit::has(error, wanted)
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
    let mut legacy = legacy_object();
    legacy.stat.mod_time = Timestamp::from_secs_nanos(-100, 0);
    meta.add_legacy(legacy).unwrap();
    assert_eq!(ids(&meta), [FIRST_VERSION, "null"]);
}

#[test]
fn a_legacy_object_is_added_once_as_the_null_version() {
    let mut meta = XlMetaV2::default();
    meta.add_legacy(legacy_object()).unwrap();
    let file_info = meta.to_file_info_for(&request("")).unwrap();
    assert!(file_info.xlv1);
    assert_eq!(file_info.version_id, "null");
    let broken = XlMetaV1Object { format: String::new(), ..legacy_object() };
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
    let mut meta = XlMetaV2::with_prefix(upstream());
    let mut file_info = object(FIRST_VERSION, FIRST_DIR, 1_000);
    file_info.metadata.insert(key("custom"), "v".to_string());
    meta.add_version(file_info).unwrap();
    assert!(meta.versions[0].meta.windows(6).any(|window| window == b"older-"), "stored with the upstream prefix");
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
fn encoding_fresh_file_info_matches_checked_append_with_inline_data() {
    let settings = XlMetaSettings { meta_prefix: upstream(), version_unix: 42, ..Default::default() };
    let data = b"object data";
    for (version_id, inline_key) in [(FIRST_VERSION, FIRST_VERSION), ("", "null")] {
        let mut file = object(version_id, FIRST_DIR, 1_000);
        file.data = Some(data.to_vec());
        file.size = data.len() as i64;
        file.parts[0].size = file.size;
        file.parts[0].actual_size = file.size;
        let mut reference = XlMetaV2::with_settings(settings);
        reference.add_version(file.clone()).unwrap();

        let (fresh, bytes) = XlMetaV2::encode_file_info(settings, file).unwrap();

        assert_eq!(bytes, encoded(&reference));
        assert_eq!(fresh.settings, settings);
        let mut decoded = XlMetaV2::default();
        decoded.load(&bytes).unwrap();
        assert_eq!(decoded.data.find(inline_key), Some(data.as_slice()));
    }
}

#[test]
fn encoding_fresh_file_info_refuses_a_corrupt_part_size() {
    let mut file = object(FIRST_VERSION, FIRST_DIR, 1_000);
    file.parts[0].size = -1;

    let error = XlMetaV2::encode_file_info(XlMetaSettings::default(), file).unwrap_err();

    assert!(is(&error, &StorageError::FileCorrupt), "{error:#}");
}

#[test]
fn encoding_shallow_versions_matches_checked_append_without_inline_data() {
    let reference = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), marker(MARKER_VERSION, 2_000)]);

    let bytes = XlMetaV2::encode_shallow_versions(reference.versions.clone());

    assert_eq!(bytes, encoded(&reference));
    let mut decoded = XlMetaV2::default();
    decoded.load(&bytes).unwrap();
    assert_eq!(ids(&decoded), [MARKER_VERSION, FIRST_VERSION]);
    assert!(decoded.data.is_empty());
}

#[test]
fn corrupt_inline_data_is_not_written() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.data = XlMetaInlineData(vec![9, 9]);
    let error = meta.append_to(Vec::new()).unwrap_err();
    assert!(error.to_string().contains("unknown version"), "{error:#}");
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
    assert_eq!(load(file_around(&[])).to_string(), "msgp: too few bytes left to read object", "no version header at all");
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

/// The prefix of the vendor name of an older server (any name that is not the default one).
fn upstream() -> MetaPrefix {
    MetaPrefix::upstream_of(&s3lite_kernel::domain::kernel::vendor::Vendor::new("older").expect("a vendor name"))
}
