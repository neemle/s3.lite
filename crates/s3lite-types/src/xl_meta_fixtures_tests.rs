//! Shared builders of the xl.meta tests: versions of an object as the drive layer hands them to `XlMetaV2`, the encoded
//! file and the older layouts of it (v1.0 to v1.2) that a drive may still hold.

use crate::cmd::xl_storage_format_v2::file_info_request::FileInfoRequest;
use crate::cmd::xl_storage_format_v2::constants::XL_VERSION_CURRENT;
use crate::cmd::xl_storage_format_v2::xl_meta_buf::XlMetaBuf;
use crate::cmd::xl_storage_format_v2::xl_meta_v2::XlMetaV2;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version::XlMetaV2Version;
use crate::cmd::xl_storage_format_v2::constants::XL_HEADER;
use crate::cmd::HIGHWAY_HASH256_S;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::xl_storage_format_v1::{ChecksumInfo, ErasureInfo, ObjectPartInfo, StatInfo, XlMetaV1Object};
use crate::cmd::xl_storage_format_v2::{

    is_indexed_meta_v2,
};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_msgp as msgp;
use s3lite_time::Timestamp;
use std::collections::HashMap;

pub(crate) const FIRST_VERSION: &str = "11111111-1111-4111-8111-111111111111";
pub(crate) const FIRST_DIR: &str = "22222222-2222-4222-8222-222222222222";
pub(crate) const SECOND_VERSION: &str = "33333333-3333-4333-8333-333333333333";
pub(crate) const SECOND_DIR: &str = "44444444-4444-4444-8444-444444444444";
pub(crate) const MARKER_VERSION: &str = "55555555-5555-4555-8555-555555555555";
pub(crate) const FREE_VERSION_ID: &str = "66666666-6666-4666-8666-666666666666";

pub(crate) fn version_bytes(version: &str) -> [u8; 16] {
    *uuid::Uuid::parse_str(version).unwrap().as_bytes()
}

pub(crate) fn key(name: &str) -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{name}")
}

/// An erasure coded object version (2 data, 2 parity blocks, one part of 10 bytes).
pub(crate) fn object(version: &str, data_dir: &str, seconds: i64) -> FileInfo {
    FileInfo {
        volume: "bucket".into(),
        name: "object".into(),
        version_id: version.into(),
        data_dir: data_dir.into(),
        mod_time: Timestamp::from_secs_nanos(seconds, 0),
        size: 10,
        metadata: HashMap::from([("etag".to_string(), "abc".to_string())]),
        parts: vec![ObjectPartInfo { number: 1, size: 10, actual_size: 10, mod_time: Timestamp::from_secs_nanos(seconds, 0), ..Default::default() }],
        erasure: ErasureInfo {
            algorithm: "ReedSolomon".into(),
            data_blocks: 2,
            parity_blocks: 2,
            block_size: 1 << 20,
            index: 1,
            distribution: vec![1, 2, 3, 4],
            checksums: vec![ChecksumInfo { part_number: 1, algorithm: HIGHWAY_HASH256_S, hash: Vec::new() }],
        },
        ..Default::default()
    }
}

/// A delete marker.
pub(crate) fn marker(version: &str, seconds: i64) -> FileInfo {
    FileInfo {
        volume: "bucket".into(),
        name: "object".into(),
        version_id: version.into(),
        deleted: true,
        mod_time: Timestamp::from_secs_nanos(seconds, 0),
        ..Default::default()
    }
}

/// An object version that moved to a remote tier.
pub(crate) fn transitioned(version: &str, data_dir: &str, seconds: i64) -> FileInfo {
    FileInfo {
        transition_status: "complete".into(),
        transitioned_obj_name: "remote-object".into(),
        transition_version_id: "remote-version".into(),
        transition_tier: "COLD".into(),
        ..object(version, data_dir, seconds)
    }
}

pub(crate) fn request(version: &str) -> FileInfoRequest<'_> {
    FileInfoRequest { volume: "bucket", path: "object", version_id: version, incl_free_vers: false, all_parts: true }
}

/// An `XlMetaV2` holding the given versions.
pub(crate) fn meta_of(versions: impl IntoIterator<Item = FileInfo>) -> XlMetaV2 {
    let mut meta = XlMetaV2::default();
    for version in versions {
        meta.add_version(version).unwrap();
    }
    meta
}

pub(crate) fn encoded(meta: &XlMetaV2) -> Vec<u8> {
    meta.append_to(Vec::new()).unwrap()
}

pub(crate) fn reload(meta: &XlMetaV2) -> XlMetaV2 {
    let mut loaded = XlMetaV2::default();
    loaded.load(&encoded(meta)).unwrap();
    loaded
}

/// The ids of the versions of `meta`, newest first.
pub(crate) fn ids(meta: &XlMetaV2) -> Vec<String> {
    meta.list_versions("bucket", "object", false).unwrap().into_iter().map(|file_info| file_info.version_id).collect()
}

/// The metadata of the versions in the stored form that the v1.0 to v1.2 layouts hold: a map with the array "Versions".
pub(crate) fn legacy_payload(meta: &XlMetaV2) -> Vec<u8> {
    let mut payload = msgp::append_map_header(Vec::new(), 1);
    payload = msgp::append_string(payload, "Versions");
    payload = msgp::append_array_header(payload, meta.versions.len() as u32);
    for version in &meta.versions {
        payload.extend_from_slice(&version.meta);
    }
    payload
}

/// The xl.meta in the layout of minor version 0 (the metadata follows the header directly), 1 (it is a bin, the inline
/// data follows) or 2 (a CRC of the metadata is added).
pub(crate) fn legacy_layout(meta: &XlMetaV2, minor: u8) -> Vec<u8> {
    let payload = legacy_payload(meta);
    let mut buffer = XL_HEADER.to_vec();
    buffer.extend_from_slice(&[1, 0, minor, 0]);
    match minor {
        0 => buffer.extend_from_slice(&payload),
        _ => {
            buffer = msgp::append_bytes(buffer, &payload);
            if minor >= 2 {
                buffer = msgp::append_uint32(buffer, xxhash_rust::xxh64::xxh64(&payload, 0) as u32);
            }
            buffer.extend_from_slice(&meta.data);
        }
    }
    buffer
}

/// The encoded xl.meta as an older release wrote it: the metadata version stored in the metadata is replaced and the CRC
/// that follows the metadata is computed again.
pub(crate) fn with_meta_version(buffer: &[u8], meta_version: u8) -> Vec<u8> {
    let mut patched = buffer.to_vec();
    // The header (4 bytes), the file version (4) and the bin 32 header (5) come first, then the header version and the metadata version.
    patched[14] = meta_version;
    let length = u32::from_be_bytes([patched[9], patched[10], patched[11], patched[12]]) as usize;
    let crc = xxhash_rust::xxh64::xxh64(&patched[13..13 + length], 0) as u32;
    patched[14 + length..18 + length].copy_from_slice(&crc.to_be_bytes());
    patched
}

/// The version that `add_version` stored at `index`, decoded (as `get_idx` returns it).
pub(crate) fn stored_version(meta: &XlMetaV2, index: usize) -> XlMetaV2Version {
    meta.get_idx(index as isize).unwrap()
}

/// Two object versions of which the older one is tiered, and the free version that tracks its remote content between
/// them: the newest object, the free version, the tiered object.
pub(crate) fn with_free_version() -> XlMetaV2 {
    let mut meta = meta_of([transitioned(FIRST_VERSION, FIRST_DIR, 1_000), object(SECOND_VERSION, SECOND_DIR, 2_000)]);
    let mut change = FileInfo { version_id: FIRST_VERSION.into(), ..Default::default() };
    change.set_tier_free_version_id(FREE_VERSION_ID);
    meta.add_free_version(change).unwrap();
    meta
}

/// The indexed metadata and the inline data of an encoded xl.meta.
pub(crate) fn indexed(meta: &XlMetaV2) -> (XlMetaBuf, XlMetaInlineData) {
    let (buffer, data) = is_indexed_meta_v2(&encoded(meta)).unwrap();
    (buffer.unwrap(), data)
}

/// A legacy (xl.json) object of 2 data and 2 parity blocks.
pub(crate) fn legacy_object() -> XlMetaV1Object {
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

/// The current layout around the metadata `payload`: header, file version, the metadata as a bin and its checksum.
pub(crate) fn file_around(payload: &[u8]) -> Vec<u8> {
    let mut file = XL_HEADER.to_vec();
    file.extend_from_slice(&XL_VERSION_CURRENT[..]);
    file = msgp::append_bytes(file, payload);
    msgp::append_uint32(file, xxhash_rust::xxh64::xxh64(payload, 0) as u32)
}

/// A source that delivers `data` and then fails after `fail_after` bytes.
pub(crate) struct Faulty<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) fail_after: usize,
    pub(crate) position: usize,
}

impl std::io::Read for Faulty<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.position >= self.fail_after {
            return Err(std::io::Error::other("the drive failed"));
        }
        let end = (self.position + buffer.len()).min(self.data.len()).min(self.fail_after);
        let count = end - self.position;
        buffer[..count].copy_from_slice(&self.data[self.position..end]);
        self.position = end;
        Ok(count)
    }
}
