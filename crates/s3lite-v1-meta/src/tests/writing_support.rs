//! What the tests of the write path share: the same write made by the server's writer and by the codec, with the bytes
//! of the two compared and both read back.
use std::collections::HashMap;

use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_time::Timestamp;
use s3lite_types::cmd::{ErasureInfo, FileInfo, ObjectPartInfo, XlMetaSettings, XlMetaV2};

use crate::drive_format;

pub const FIRST: &str = "11111111-1111-4111-8111-111111111111";
pub const SECOND: &str = "22222222-2222-4222-8222-222222222222";
pub const THIRD: &str = "33333333-3333-4333-8333-333333333333";
pub const DIR: &str = "44444444-4444-4444-8444-444444444444";

pub fn settings(prefix: MetaPrefix, max_versions: i64) -> XlMetaSettings {
    XlMetaSettings { meta_prefix: prefix, version_unix: 77, max_versions }
}

/// Every spelling of the internal prefix a drive can write.
pub fn prefixes() -> Vec<MetaPrefix> {
    let mut found = vec![MetaPrefix::S3lite];
    for name in ["s3lite", "amz", "minio", "acme"] {
        found.push(MetaPrefix::upstream_of(&Vendor::new(name).unwrap()));
    }
    found
}

pub fn info(id: &str, seconds: i64) -> FileInfo {
    let mut found = FileInfo::default();
    found.version_id = id.to_string();
    found.data_dir = DIR.to_string();
    found.size = 1000;
    found.mod_time = Timestamp::from_secs_nanos(seconds, 5);
    found.erasure = ErasureInfo {
        data_blocks: 2,
        parity_blocks: 2,
        block_size: 1 << 20,
        index: 1,
        distribution: vec![1, 2, 3, 4],
        ..ErasureInfo::default()
    };
    found.parts = vec![ObjectPartInfo { number: 1, size: 1000, actual_size: 1000, ..ObjectPartInfo::default() }];
    found.metadata = HashMap::from([("etag".to_string(), "abc".to_string())]);
    found
}

pub fn marker_info(id: &str, seconds: i64) -> FileInfo {
    let mut found = FileInfo::default();
    found.version_id = id.to_string();
    found.deleted = true;
    found.mod_time = Timestamp::from_secs_nanos(seconds, 0);
    found
}

pub fn server_add(settings: XlMetaSettings, record: &[u8], file_info: &FileInfo) -> anyhow::Result<Vec<u8>> {
    let mut server = XlMetaV2::with_settings(settings);
    if !record.is_empty() {
        server.load(record)?;
    }
    server.add_version(file_info.clone())?;
    server.append_to(Vec::new())
}

pub fn server_update(settings: XlMetaSettings, record: &[u8], file_info: &FileInfo) -> anyhow::Result<Vec<u8>> {
    let mut server = XlMetaV2::with_settings(settings);
    server.load(record)?;
    server.update_object_version(file_info.clone())?;
    server.append_to(Vec::new())
}

/// Both readers take the bytes, and the codec writes them again as they are.
pub fn read_back(settings: XlMetaSettings, bytes: &[u8], case: &str) {
    let mut server = XlMetaV2::with_settings(settings);
    server.load(bytes).unwrap_or_else(|error| panic!("{case}: the server cannot read it: {error}"));
    assert_eq!(server.append_to(Vec::new()).unwrap(), bytes, "{case}: the server writes it again");
    let format = drive_format(settings);
    let journal = format.decode(bytes).unwrap_or_else(|error| panic!("{case}: the codec cannot read it: {error}"));
    assert_eq!(format.encode(&journal).unwrap(), bytes, "{case}: the codec writes it again");
}

/// The write by the codec of `file_info` to `record` is the write of the server, byte for byte; returns the bytes.
pub fn same_add(settings: XlMetaSettings, record: &[u8], file_info: &FileInfo, case: &str) -> Vec<u8> {
    let expected = server_add(settings, record, file_info).unwrap();
    let written = drive_format(settings).with_version(record, file_info).unwrap();
    assert_eq!(written, expected, "{case}");
    read_back(settings, &written, case);
    written
}

pub fn same_update(settings: XlMetaSettings, record: &[u8], file_info: &FileInfo, case: &str) -> Vec<u8> {
    let expected = server_update(settings, record, file_info).unwrap();
    let written = drive_format(settings).with_updated_metadata(record, file_info).unwrap();
    assert_eq!(written, expected, "{case}");
    read_back(settings, &written, case);
    written
}

/// Both refuse, with the same words.
pub fn same_refusal(settings: XlMetaSettings, record: &[u8], file_info: &FileInfo, case: &str) {
    let expected = server_add(settings, record, file_info).unwrap_err();
    let refused = drive_format(settings).with_version(record, file_info).unwrap_err();
    assert_eq!(refused.to_string(), expected.to_string(), "{case}");
}

/// Both writers answer alike to the same record: the same bytes, or the same words of refusal.
pub fn alike(expected: anyhow::Result<Vec<u8>>, found: anyhow::Result<Vec<u8>>, case: &str) {
    match (expected, found) {
        (Ok(expected), Ok(found)) => assert_eq!(found, expected, "{case}"),
        (Err(expected), Err(found)) => assert_eq!(found.to_string(), expected.to_string(), "{case}"),
        (expected, found) => panic!("{case}: the server {expected:?}, the codec {found:?}"),
    }
}

/// What the two writers make of adding `file_info` to the same `record`.
pub fn add_alike(settings: XlMetaSettings, record: &[u8], file_info: &FileInfo, case: &str) {
    alike(
        server_add(settings, record, file_info),
        drive_format(settings).with_version(record, file_info),
        case,
    );
}

/// What the two writers make of updating the metadata of `file_info` in the same `record`.
pub fn update_alike(settings: XlMetaSettings, record: &[u8], file_info: &FileInfo, case: &str) {
    alike(
        server_update(settings, record, file_info),
        drive_format(settings).with_updated_metadata(record, file_info),
        case,
    );
}
