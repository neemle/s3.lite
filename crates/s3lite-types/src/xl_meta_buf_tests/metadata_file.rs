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
use crate::xl_meta_buf_tests::read_versions::{metadata_only, read_metadata};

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
