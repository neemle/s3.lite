use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_utils::{
    FileInfoOpts, corrupt_guard, get_all_file_info_versions, get_file_info,
    get_file_info_versions, hash_deterministic_bytes, hash_deterministic_string,
};
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, META_DATA_READ_DEFAULT, XL_FLAG_FREE_VERSION, XL_HEADER_VERSION, XL_META_VERSION,
    XlMetaBuf, XlMetaV2, XlMetaV2VersionHeader, is_indexed_meta_v2, read_xl_meta_no_data,
};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::reloc::erasure::TIME_SENTINEL1970;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, FREE_VERSION_ID, Faulty, MARKER_VERSION, SECOND_DIR, SECOND_VERSION,
    encoded, indexed, legacy_layout, legacy_payload, marker, meta_of, object, stored_version,
    version_bytes, with_free_version,
};
use s3lite_time::Timestamp;
use crate::xl_meta_buf_tests::constants::SECOND;

fn is(error: &anyhow::Error, wanted: &StorageError) -> bool {
    s3lite_errkit::has(error, wanted)
}

fn file_info_of(meta: &XlMetaV2, version: &str) -> anyhow::Result<FileInfo> {
    indexed(meta).0.to_file_info("bucket", "object", version, true)
}

#[test]
fn the_indexed_read_finds_the_latest_version_or_the_one_asked_for() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000), object("", FIRST_DIR, 500)]);
    let latest = file_info_of(&meta, "").unwrap();
    assert_eq!((latest.version_id.as_str(), latest.is_latest, latest.num_versions), (SECOND_VERSION, true, 3));
    assert_eq!(latest.successor_mod_time.unix_nanos(), Timestamp::default().unix_nanos());
    assert_eq!(latest.parts.len(), 1);

    let older = file_info_of(&meta, FIRST_VERSION).unwrap();
    assert_eq!((older.is_latest, older.successor_mod_time.unix_nanos()), (false, 2_000 * SECOND));
    assert_eq!(file_info_of(&meta, "null").unwrap().version_id, "");

    let without_parts = indexed(&meta).0.to_file_info("bucket", "object", SECOND_VERSION, false).unwrap();
    assert!(without_parts.parts.is_empty());

    assert!(is(&file_info_of(&meta, MARKER_VERSION).unwrap_err(), &StorageError::FileVersionNotFound));
    assert!(is(&file_info_of(&meta, "not-a-uuid").unwrap_err(), &StorageError::FileVersionNotFound));
    assert!(is(&file_info_of(&XlMetaV2::default(), "").unwrap_err(), &StorageError::FileNotFound));
}

#[test]
fn the_indexed_read_skips_free_versions_unless_they_are_asked_for() {
    let meta = with_free_version();
    let latest = file_info_of(&meta, "").unwrap();
    assert_eq!((latest.version_id.as_str(), latest.num_versions), (SECOND_VERSION, 2), "a free version is no version of the object");
    let free = file_info_of(&meta, FREE_VERSION_ID).unwrap();
    assert!(free.tier_free_version());
    assert_eq!(free.transitioned_obj_name, "remote-object");
    let tiered = file_info_of(&meta, FIRST_VERSION).unwrap();
    assert!(!tiered.is_latest);
    assert_eq!(tiered.num_versions, 2);

    let mut only_free = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    only_free.versions[0].header.flags = XL_FLAG_FREE_VERSION;
    assert!(is(&file_info_of(&only_free, "").unwrap_err(), &StorageError::FileNotFound), "only free versions");
}

#[test]
fn a_version_that_does_not_decode_is_an_error_only_when_it_is_the_one_read() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000)]);
    meta.versions[0].meta = vec![0xc1];
    assert!(file_info_of(&meta, "").is_err(), "the latest does not decode");
    assert_eq!(file_info_of(&meta, FIRST_VERSION).unwrap().version_id, FIRST_VERSION, "the others do");
}

#[test]
fn the_indexed_list_gives_every_version_and_refuses_one_that_is_not_valid() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000), marker(MARKER_VERSION, 2_000)]);
    let listed = indexed(&meta).0.list_versions("bucket", "object", true).unwrap();
    assert_eq!(listed.iter().map(|file_info| file_info.version_id.as_str()).collect::<Vec<_>>(), [MARKER_VERSION, FIRST_VERSION]);
    assert!(listed[0].is_latest && !listed[1].is_latest);
    assert_eq!(listed[1].successor_mod_time.unix_nanos(), 2_000 * SECOND);
    assert!(listed.iter().all(|file_info| file_info.num_versions == 2));
    assert!(indexed(&XlMetaV2::default()).0.list_versions("bucket", "object", true).unwrap().is_empty());

    let mut invalid = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut stored = stored_version(&invalid, 0);
    stored.object_v2.as_mut().unwrap().mod_time = 0;
    invalid.versions[0].meta = stored.encode_msg(Vec::new());
    assert!(is(&indexed(&invalid).0.list_versions("bucket", "object", true).unwrap_err(), &StorageError::FileCorrupt));

    let mut garbage = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    garbage.versions[0].meta = vec![0xc1];
    assert!(indexed(&garbage).0.list_versions("bucket", "object", true).is_err());
}

#[test]
fn the_latest_delete_marker_is_read_from_the_headers_alone() {
    let delete_marker_latest = |meta: &XlMetaV2| indexed(meta).0.is_latest_delete_marker();
    assert!(delete_marker_latest(&XlMetaV2::default()), "no versions");
    assert!(delete_marker_latest(&meta_of([marker(MARKER_VERSION, 2_000), object(FIRST_VERSION, FIRST_DIR, 1_000)])));
    assert!(!delete_marker_latest(&meta_of([object(FIRST_VERSION, FIRST_DIR, 2_000), marker(MARKER_VERSION, 1_000)])));
    assert!(!delete_marker_latest(&with_free_version()), "free versions are skipped");
    let mut only_free = meta_of([marker(MARKER_VERSION, 1_000)]);
    only_free.versions[0].header.flags = XL_FLAG_FREE_VERSION;
    assert!(delete_marker_latest(&only_free));
    assert!(!XlMetaBuf(vec![1, 2, 3]).is_latest_delete_marker(), "a buffer that does not decode");
}

#[test]
fn all_hidden_tells_whether_a_listing_shows_nothing_of_the_object() {
    let hidden = |meta: &XlMetaV2, top_delete_marker: bool| indexed(meta).0.all_hidden(top_delete_marker);
    assert!(hidden(&XlMetaV2::default(), false));
    let mut only_free = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    only_free.versions[0].header.flags = XL_FLAG_FREE_VERSION;
    assert!(hidden(&only_free, false));
    let marker_on_top = meta_of([marker(MARKER_VERSION, 2_000), object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    assert!(hidden(&marker_on_top, true), "the marker hides the object when asked to");
    assert!(!hidden(&marker_on_top, false));
    assert!(!hidden(&with_free_version(), true));
    assert!(!XlMetaBuf(vec![1, 2, 3]).all_hidden(true), "a buffer that does not decode");
}

#[test]
fn the_index_of_a_file_is_read_with_its_checksum_and_inline_data() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.data.replace(FIRST_VERSION, &[4, 5]);
    let (buffer, data) = is_indexed_meta_v2(&encoded(&meta)).unwrap();
    assert!(buffer.is_some());
    assert_eq!(data.find(FIRST_VERSION), Some([4u8, 5].as_slice()));

    // What is not an xl.meta of the current layout has no index.
    for other in [b"not an xl.meta".to_vec(), legacy_layout(&meta, 2), legacy_layout(&meta, 0)] {
        let (buffer, data) = is_indexed_meta_v2(&other).unwrap();
        assert!(buffer.is_none() && data.is_empty());
    }

    let mut wrong_checksum = encoded(&meta);
    wrong_checksum[20] ^= 0xff;
    assert!(is(&is_indexed_meta_v2(&wrong_checksum).err().unwrap(), &StorageError::FileCorrupt));
    assert!(is_indexed_meta_v2(&encoded(&meta)[..13]).is_err(), "cut inside the metadata");
    let length = u32::from_be_bytes([encoded(&meta)[9], encoded(&meta)[10], encoded(&meta)[11], encoded(&meta)[12]]) as usize;
    assert!(is_indexed_meta_v2(&encoded(&meta)[..13 + length + 1]).is_err(), "cut inside the checksum");

    let mut with_garbage = encoded(&meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]));
    with_garbage.extend_from_slice(&[9, 9]);
    assert!(is_indexed_meta_v2(&with_garbage).unwrap().1.is_empty(), "damaged inline data is dropped");
}

#[test]
fn the_helpers_read_through_the_index_or_the_full_load() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut inline = object(SECOND_VERSION, SECOND_DIR, 2_000);
    inline.data = Some(vec![7, 7, 7]);
    inline.size = 3;
    meta.add_version(inline).unwrap();
    for buffer in [encoded(&meta), legacy_layout(&meta, 2)] {
        let latest = get_file_info(&buffer, "bucket", "object", "", FileInfoOpts::default()).unwrap();
        assert_eq!(latest.version_id, SECOND_VERSION);
        assert_eq!(latest.data, None, "the data is read only when it is asked for");
        let with_data = get_file_info(&buffer, "bucket", "object", "", FileInfoOpts { data: true, ..Default::default() }).unwrap();
        assert_eq!(with_data.data.as_deref(), Some([7u8, 7, 7].as_slice()));
        let without_inline = get_file_info(&buffer, "bucket", "object", FIRST_VERSION, FileInfoOpts { data: true, ..Default::default() }).unwrap();
        assert_eq!(without_inline.data, None);
    }
}

#[test]
fn inline_data_of_the_null_version_is_found_by_the_null_key_or_by_the_data_directory() {
    let mut meta = meta_of([object("", FIRST_DIR, 1_000)]);
    meta.data.replace("null", &[1]);
    let found = get_file_info(&encoded(&meta), "bucket", "object", "", FileInfoOpts { data: true, ..Default::default() }).unwrap();
    assert_eq!(found.data.as_deref(), Some([1u8].as_slice()));

    // The data stored under the data directory by an old release.
    let mut by_directory = meta_of([object("", FIRST_DIR, 1_000)]);
    by_directory.data.replace(FIRST_DIR, &[2]);
    let found = get_file_info(&encoded(&by_directory), "bucket", "object", "", FileInfoOpts { data: true, ..Default::default() }).unwrap();
    assert_eq!(found.data.as_deref(), Some([2u8].as_slice()));
}

#[test]
fn an_object_with_no_versions_reads_as_deleted() {
    let empty = encoded(&XlMetaV2::default());
    let file_info = get_file_info(&empty, "bucket", "object", "", FileInfoOpts::default()).unwrap();
    assert!(file_info.deleted && file_info.is_latest);
    assert_eq!((file_info.volume.as_str(), file_info.name.as_str(), file_info.version_id.as_str()), ("bucket", "object", ""));
    assert_eq!(file_info.mod_time.unix_nanos(), TIME_SENTINEL1970.unix_nanos());
    let asked_for_a_version = get_file_info(&empty, "bucket", "object", SECOND_VERSION, FileInfoOpts::default()).unwrap_err();
    assert!(is(&asked_for_a_version, &StorageError::FileVersionNotFound), "{asked_for_a_version:#}");
    // The same for a file of an older layout.
    let older = get_file_info(&legacy_layout(&XlMetaV2::default(), 2), "bucket", "object", "", FileInfoOpts::default()).unwrap();
    assert!(older.deleted && older.is_latest);

    let all = get_all_file_info_versions(&empty, "bucket", "object", true).unwrap();
    assert_eq!(all.versions.len(), 1);
    assert!(all.versions[0].deleted && all.versions[0].is_latest);
    assert_eq!(all.latest_mod_time.unix_nanos(), TIME_SENTINEL1970.unix_nanos());
}

#[test]
fn a_file_that_cannot_be_read_is_an_error_and_never_a_panic() {
    assert!(get_file_info(b"nothing", "bucket", "object", "", FileInfoOpts::default()).is_err());
    assert!(get_all_file_info_versions(b"nothing", "bucket", "object", true).is_err());
    let missing = get_file_info(&encoded(&meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)])), "bucket", "object", SECOND_VERSION, FileInfoOpts::default()).unwrap_err();
    assert!(is(&missing, &StorageError::FileVersionNotFound), "{missing:#}");
    let broken: anyhow::Result<()> = corrupt_guard(|| panic!("a decode went wrong"));
    assert!(is(&broken.unwrap_err(), &StorageError::FileCorrupt));
    assert_eq!(corrupt_guard(|| Ok(5)).unwrap(), 5);
}

#[test]
fn all_versions_are_listed_for_heal_with_the_free_versions_among_them() {
    let buffer = encoded(&with_free_version());
    let all = get_file_info_versions(&buffer, "bucket", "object", true).unwrap();
    assert_eq!(all.versions.len(), 3, "heal wants every one");
    assert!(all.free_versions.is_empty());
}

#[test]
fn the_listing_of_an_object_puts_the_free_versions_apart() {
    let buffer = encoded(&with_free_version());
    let listing = get_file_info_versions(&buffer, "bucket", "object", false).unwrap();
    assert_eq!(listing.versions.iter().map(|file_info| file_info.version_id.as_str()).collect::<Vec<_>>(), [SECOND_VERSION, FIRST_VERSION]);
    assert_eq!(listing.free_versions.len(), 1);
    assert_eq!(listing.free_versions[0].version_id, FREE_VERSION_ID);
    assert!(listing.versions[0].is_latest && !listing.versions[1].is_latest);
    assert_eq!(listing.versions[1].successor_mod_time.unix_nanos(), 2_000 * SECOND, "the successor skips the free version");
    assert!(listing.versions.iter().all(|file_info| file_info.num_versions == 2));
    assert_eq!(listing.latest_mod_time.unix_nanos(), 2_000 * SECOND);

    let nothing = get_file_info_versions(&encoded(&XlMetaV2::default()), "bucket", "object", false).unwrap();
    assert_eq!(nothing.versions.len(), 1, "an empty file is one deleted entry");
}

#[test]
fn the_hash_of_a_map_does_not_depend_on_its_order() {
    let forward = [("a".to_string(), "1".to_string()), ("b".to_string(), "2".to_string())];
    let backward = [forward[1].clone(), forward[0].clone()];
    let hash = |entries: &[(String, String)]| hash_deterministic_string(entries.iter().map(|(name, value)| (name, value)));
    assert_eq!(hash(&forward), hash(&backward));
    assert_ne!(hash(&forward), hash(&forward[..1]));
    assert_ne!(hash(&[("a".to_string(), "2".to_string()), ("b".to_string(), "1".to_string())]), hash(&forward), "a key is not interchangeable with a value");

    let bytes = [("a".to_string(), vec![1u8]), ("b".to_string(), vec![2u8])];
    let swapped = [bytes[1].clone(), bytes[0].clone()];
    let hash_bytes = |entries: &[(String, Vec<u8>)]| hash_deterministic_bytes(entries.iter().map(|(name, value)| (name, value)));
    assert_eq!(hash_bytes(&bytes), hash_bytes(&swapped));
    assert_ne!(hash_bytes(&bytes), hash_bytes(&bytes[..1]));
}

pub(super) fn metadata_only(meta: &XlMetaV2) -> Vec<u8> {
    let mut without_data = meta.clone();
    without_data.data = XlMetaInlineData::default();
    encoded(&without_data)
}

pub(super) fn read_metadata(buffer: &[u8]) -> anyhow::Result<Vec<u8>> {
    read_xl_meta_no_data(&mut &buffer[..], buffer.len() as i64)
}
