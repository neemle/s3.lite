//! The reads that work on the indexed metadata of an xl.meta without decoding every version, and the helpers that choose
//! between them and the full load: `get_file_info`, the version listings and the read of the metadata part of a file.
use anyhow::anyhow;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_utils::{
    FileInfoOpts, corrupt_guard, get_all_file_info_versions, get_file_info, get_file_info_versions,
    hash_deterministic_bytes, hash_deterministic_string,
};
use crate::cmd::xl_storage_format_v2::{
    DELETE_TYPE, META_DATA_READ_DEFAULT, XL_FLAG_FREE_VERSION, XL_HEADER_VERSION, XL_META_VERSION,
    XlMetaBuf, XlMetaV2, XlMetaV2VersionHeader, is_indexed_meta_v2, read_xl_meta_no_data,
};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use s3lite_hash::internal::hash;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::reloc::erasure::TIME_SENTINEL1970;
use crate::xl_meta_fixtures_tests::{
    FIRST_DIR, FIRST_VERSION, FREE_VERSION_ID, Faulty, MARKER_VERSION, SECOND_DIR, SECOND_VERSION,
    encoded, indexed, legacy_layout, legacy_payload, marker, meta_of, object, stored_version,
    version_bytes, with_free_version,
};
use s3lite_time::Timestamp;

const SECOND: i64 = 1_000_000_000;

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

fn metadata_only(meta: &XlMetaV2) -> Vec<u8> {
    let mut without_data = meta.clone();
    without_data.data = XlMetaInlineData::default();
    encoded(&without_data)
}

fn read_metadata(buffer: &[u8]) -> anyhow::Result<Vec<u8>> {
    read_xl_meta_no_data(&mut &buffer[..], buffer.len() as i64)
}

#[test]
fn reading_the_metadata_of_a_file_leaves_the_inline_data_behind() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.data.replace(FIRST_VERSION, &[3; 1000]);
    assert_eq!(read_metadata(&encoded(&meta)).unwrap(), metadata_only(&meta), "a small file");

    // A file larger than the first read: the metadata reaches beyond it, the data follows.
    let mut large = XlMetaV2::default();
    for index in 0..60u8 {
        let version = uuid::Uuid::from_bytes([index + 1; 16]).to_string();
        large.add_version(object(&version, FIRST_DIR, 1_000 + index as i64)).unwrap();
    }
    large.data.replace(FIRST_VERSION, &[3; 5000]);
    let buffer = encoded(&large);
    assert!(buffer.len() > META_DATA_READ_DEFAULT && metadata_only(&large).len() > META_DATA_READ_DEFAULT);
    assert_eq!(read_metadata(&buffer).unwrap(), metadata_only(&large));

    // The metadata inside the first read of a large file.
    let mut small_meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    small_meta.data.replace(FIRST_VERSION, &[3; 5000]);
    assert_eq!(read_metadata(&encoded(&small_meta)).unwrap(), metadata_only(&small_meta));
}

#[test]
fn the_older_layouts_and_other_files_are_read_as_they_are_or_cut_after_their_metadata() {
    let mut meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    meta.data.replace(FIRST_VERSION, &[3; 100]);
    assert_eq!(read_metadata(&legacy_layout(&meta, 0)).unwrap(), legacy_layout(&meta, 0), "the first layout has no data to cut");
    let first = legacy_layout(&meta, 1);
    assert_eq!(read_metadata(&first).unwrap(), first[..first.len() - meta.data.len()].to_vec());
    let second = legacy_layout(&meta, 2);
    assert_eq!(read_metadata(&second).unwrap(), second[..second.len() - meta.data.len()].to_vec());
    assert_eq!(read_metadata(b"{\"version\":\"1.0.1\"}").unwrap(), b"{\"version\":\"1.0.1\"}", "not an xl.meta");

    // The same for files larger than the first read.
    let mut large_json = vec![b' '; 6000];
    large_json[0] = b'{';
    assert_eq!(read_metadata(&large_json).unwrap(), large_json);
    let mut large_first = legacy_layout(&meta, 0);
    large_first.resize(6000, 0);
    assert_eq!(read_metadata(&large_first).unwrap(), large_first);
}

#[test]
fn a_file_with_an_unknown_version_is_refused() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let mut future_minor = encoded(&meta);
    future_minor[6] = 9;
    assert_eq!(read_metadata(&future_minor).unwrap_err().to_string(), "unknown minor metadata version");
    let mut zero_major = encoded(&meta);
    zero_major[4] = 0;
    assert_eq!(read_metadata(&zero_major).unwrap_err().to_string(), "unknown major metadata version");
}

#[test]
fn a_file_cut_or_failing_inside_the_metadata_is_an_error() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let buffer = encoded(&meta);
    let length = u32::from_be_bytes([buffer[9], buffer[10], buffer[11], buffer[12]]) as usize;

    let short_read = read_xl_meta_no_data(&mut &buffer[..20], buffer.len() as i64).unwrap_err();
    assert!(short_read.to_string().starts_with("readXLMetaNoData(io.ReadFull)"), "{short_read}");

    let mut no_bin = buffer.clone();
    no_bin[8] = 0xc1;
    let error = read_metadata(&no_bin).unwrap_err();
    assert!(error.to_string().contains("unknown metadata version"), "{error}");

    let cut_checksum = &buffer[..13 + length];
    let error = read_metadata(cut_checksum).unwrap_err();
    assert_eq!(error.to_string(), "readXLMetaNoData(read_meta): unknown metadata version msgp: too few bytes left to read object");
    let mut checksum_marker = buffer[..13 + length + 5].to_vec();
    checksum_marker[13 + length] = 0xc1;
    let error = read_metadata(&checksum_marker).unwrap_err();
    assert!(error.to_string().contains("unknown metadata version"), "{error}");

    // The size claims more than the source has.
    let missing = read_xl_meta_no_data(&mut &buffer[..], buffer.len() as i64 + 10).unwrap_err();
    assert!(missing.to_string().starts_with("readXLMetaNoData(io.ReadFull)"), "{missing}");
}

#[test]
fn a_failing_drive_in_the_middle_of_the_metadata_is_reported() {
    let mut large = XlMetaV2::default();
    for index in 0..60u8 {
        let version = uuid::Uuid::from_bytes([index + 1; 16]).to_string();
        large.add_version(object(&version, FIRST_DIR, 1_000 + index as i64)).unwrap();
    }
    large.data.replace(FIRST_VERSION, &[3; 5000]);
    let buffer = encoded(&large);
    let mut drive = Faulty { data: &buffer, fail_after: META_DATA_READ_DEFAULT + 10, position: 0 };
    let error = read_xl_meta_no_data(&mut drive, buffer.len() as i64).unwrap_err();
    assert!(error.to_string().starts_with("readXLMetaNoData(readMore)"), "{error}");

    // A source that ends where the size says there is more.
    let mut short = Faulty { data: &buffer[..META_DATA_READ_DEFAULT + 10], fail_after: usize::MAX, position: 0 };
    let error = read_xl_meta_no_data(&mut short, buffer.len() as i64).unwrap_err();
    assert!(error.to_string().starts_with("readXLMetaNoData(readMore)"), "{error}");
}

#[test]
fn a_buffer_that_is_too_short_for_its_metadata_is_corrupt() {
    // The size says the file ends right after the metadata, but the metadata claims more.
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    let buffer = encoded(&meta);
    let length = u32::from_be_bytes([buffer[9], buffer[10], buffer[11], buffer[12]]) as usize;
    let cut = &buffer[..13 + length - 1];
    let error = read_xl_meta_no_data(&mut &cut[..], cut.len() as i64).unwrap_err();
    let message = error.to_string();
    assert!(message.starts_with("buffer shorter than expected (buflen: ") && message.ends_with("file is corrupted"), "{message}");
}

/// An indexed xl.meta of one version whose header is `header` and whose metadata is empty.
fn buf_with_header_bytes(header: &[u8]) -> XlMetaBuf {
    let mut bytes = s3lite_msgp::append_uint(Vec::new(), XL_HEADER_VERSION as u64);
    bytes = s3lite_msgp::append_uint(bytes, XL_META_VERSION as u64);
    bytes = s3lite_msgp::append_int(bytes, 1);
    bytes = s3lite_msgp::append_bytes(bytes, header);
    XlMetaBuf(s3lite_msgp::append_bytes(bytes, &[0xc0]))
}

#[test]
fn a_header_that_does_not_decode_ends_the_header_scans_without_an_answer() {
    let broken = buf_with_header_bytes(&[0xc1, 0xc1]);
    assert!(!broken.is_latest_delete_marker(), "no answer is no delete marker");
    assert!(broken.all_hidden(true), "the listing finds nothing it could show before the damage");
    assert!(file_info_of_buf(&broken).is_err());
    let valid_header = XlMetaV2VersionHeader { version_id: version_bytes(FIRST_VERSION), mod_time: SECOND, type_: DELETE_TYPE, ..Default::default() }.encode_msg(Vec::new());
    let fine = buf_with_header_bytes(&valid_header);
    assert!(fine.is_latest_delete_marker());
    assert!(fine.all_hidden(true) && !fine.all_hidden(false));
}

fn file_info_of_buf(buffer: &XlMetaBuf) -> anyhow::Result<FileInfo> {
    buffer.to_file_info("bucket", "object", "", true)
}

#[test]
fn a_metadata_length_beyond_the_file_is_an_error_for_the_layouts_with_and_without_a_checksum() {
    let meta = meta_of([object(FIRST_VERSION, FIRST_DIR, 1_000)]);
    for minor in [1u8, 2] {
        let mut buffer = legacy_layout(&meta, minor);
        // The metadata is a bin 8 or 16: claim 60000 bytes in a bin 32.
        let payload = legacy_payload(&meta);
        let header_length = s3lite_msgp::append_bytes(Vec::new(), &payload).len() - payload.len();
        let mut claimed = buffer[..8].to_vec();
        claimed.extend_from_slice(&[0xc6, 0, 0, 0xea, 0x60]);
        claimed.extend_from_slice(&buffer[8 + header_length..]);
        buffer = claimed;
        let error = read_metadata(&buffer).unwrap_err();
        if minor == 1 {
            assert_eq!(error.to_string(), "unexpected end of file");
        } else {
            let message = error.to_string();
            assert!(message.starts_with("buffer shorter than expected (buflen: ") && message.ends_with("want: 60013): file is corrupted"), "{message}");
        }
    }
}

#[test]
fn a_file_of_the_older_layout_with_only_free_versions_lists_none() {
    let mut meta = with_free_version();
    meta.versions.retain(|version| version.header.free_version());
    for buffer in [encoded(&meta), legacy_layout(&meta, 2)] {
        let listing = get_file_info_versions(&buffer, "bucket", "object", false).unwrap();
        assert!(listing.versions.is_empty());
        assert_eq!(listing.free_versions.len(), 1);
    }
    let all = get_all_file_info_versions(&legacy_layout(&with_free_version(), 2), "bucket", "object", true).unwrap();
    assert_eq!(all.versions.len(), 3);
}
