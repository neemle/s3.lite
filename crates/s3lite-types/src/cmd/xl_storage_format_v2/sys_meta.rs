use s3lite_msgp as msgp;
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::cmd::xl_storage_format_v1::{ObjectPartInfo, XlMetaV1Object, is_xl_meta_erasure_info_valid};
use crate::prelude::Result;
use s3lite_kernel::domain::kernel::metaprefix::{
    MetaPrefix, has_internal_prefix, has_internal_prefix_longer, to_logical,
};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;
use indexmap::IndexMap;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::xl_storage_format_utils::{corrupt_guard, hash_deterministic_bytes, hash_deterministic_string};
use crate::reloc::ilm::{
    TRANSITIONED_OBJECT_NAME, TRANSITIONED_VERSION_ID, TRANSITION_STATUS, TRANSITION_TIER,
    is_restored_object_on_disk,
};
use crate::reloc::misc::get_internal_replication_state;
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use std::collections::HashMap;
use crate::internal::bucket::{lifecycle, replication};
use crate::cmd::xl_storage_meta_inline::XlMetaInlineData;
use crate::cmd::xl_storage_meta_prefix::XlMetaSettings;
use crate::reloc::erasure::{
    TIER_FVID, TIER_FV_MARKER, VERSION_PURGE_STATUS_KEY, X_SRV_DATA_MOV, X_SRV_HEALING,
    parse_internal_replication_state,
};
use crate::reloc::replication::{REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS, REPLICA_TIMESTAMP, equals};
use crate::internal::bpool;
use crate::internal::config::storageclass;
use crate::cmd::subsys_log::storage_log_if;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use crate::cmd::xl_storage_delete_marker::delete_marker_metadata;
use crate::domain::types::typed_errors::RequestError;
use crate::cmd::xl_storage_format_v2::constants::{META_DATA_POOL, META_DATA_READ_DEFAULT, XL_HEADER, XL_HEADER_VERSION, XL_META_VERSION, XL_VERSION_MAJOR};
use crate::cmd::xl_storage_format_v2::bytes_version::bytes_contains;
use crate::cmd::xl_storage_format_v2::no_data_reader::NoDataReader;
use crate::cmd::xl_storage_format_v2::xl_meta_buf::XlMetaBuf;

// ---- local helpers (Go stdlib: time.Unix / UnixNano / uuid.UUID.String, msgp codegen replacement) ----

// time.Unix(0, ns).UTC()
pub(super) fn time_unix_nano(ns: i64) -> Timestamp {
    Timestamp(chrono::DateTime::<chrono::Utc>::from_timestamp_nanos(ns))
}

// t.UTC().Format(time.RFC3339Nano)
pub(crate) fn rfc3339_nano(time: &Timestamp) -> String {
    // Go's time.RFC3339Nano: the fraction has no trailing zeros
    let utc = time.with_timezone(&chrono::Utc);
    let seconds = utc.format("%Y-%m-%dT%H:%M:%S");
    let nanoseconds = utc.timestamp_subsec_nanos();
    if nanoseconds == 0 {
        return format!("{seconds}Z");
    }
    format!("{seconds}.{}Z", format!("{nanoseconds:09}").trim_end_matches('0'))
}

// uuid.UUID(b).String()
pub(super) fn uuid_string(bytes: [u8; 16]) -> String {
    uuid::Uuid::from_bytes(bytes).to_string()
}

// string(m[k])
// The internal keys the code looks up are spelled with the logical prefix. A version that went through `unmarshalV` has
// them in that spelling; one decoded by the plain msgp codec still has what is stored, which may be the upstream
// spelling, so the lookups try both.
pub(crate) fn sys_get<'a>(map: &'a IndexMap<String, Vec<u8>>, key: &str) -> Option<&'a Vec<u8>> {
    map.get(key).or_else(|| map.get(&*MetaPrefix::Upstream.to_stored(key)))
}

pub(crate) fn sys_has(map: &IndexMap<String, Vec<u8>>, key: &str) -> bool {
    sys_get(map, key).is_some()
}

pub(super) fn sys_string(map: &IndexMap<String, Vec<u8>>, key: &str) -> String {
    sys_get(map, key).map_or_else(String::new, |value| String::from_utf8_lossy(value).to_string())
}

// len(k) > len(ReservedMetadataPrefixLower) && strings.EqualFold(k[:len(ReservedMetadataPrefixLower)], ReservedMetadataPrefixLower),
// for the prefix of either spelling (see `xl_storage_meta_prefix`)
pub(super) fn has_reserved_prefix_longer_equal_fold(key: &str) -> bool {
    has_internal_prefix_longer(key)
}

/// checkXL2V1 will check if the metadata has correct header and is a known major version.
/// The remaining payload and versions are returned.
pub fn check_xl2_v1(buffer: &[u8]) -> Result<(&[u8], u16, u16)> {
    if buffer.len() <= 8 {
        return Err(anyhow!("xlMeta: no data"));
    }

    if buffer[..4] != XL_HEADER[..] {
        return Err(anyhow!("xlMeta: unknown XLv2 header, expected {:?}, got {:?}", &XL_HEADER[..4], &buffer[..4]));
    }

    let (major, minor): (u16, u16);
    if &buffer[4..8] == b"1   " {
        // Set as 1,0.
        major = 1;
        minor = 0;
    } else {
        major = u16::from_le_bytes([buffer[4], buffer[5]]);
        minor = u16::from_le_bytes([buffer[6], buffer[7]]);
    }
    if major > XL_VERSION_MAJOR {
        return Err(anyhow!("xlMeta: unknown major version {} found", major));
    }

    Ok((&buffer[8..], major, minor))
}

pub fn is_xl2_v1_format(buffer: &[u8]) -> bool {
    check_xl2_v1(buffer).is_ok()
}

/// Whether the system metadata key is one that is used only for creating the free-version.
pub(super) fn is_free_version_bookkeeping_key(key: &str, tier_fvid_key: &str, tier_fv_marker_key: &str) -> bool {
    if !has_reserved_prefix_longer_equal_fold(key) {
        return false;
    }
    let logical = to_logical(key);
    &*logical == tier_fvid_key || &*logical == tier_fv_marker_key
}

/// metaDataPoolGet will return a byte slice with capacity at least metaDataReadDefault.
/// It will be length 0.
pub fn meta_data_pool_get() -> Vec<u8> {
    let mut buffer = META_DATA_POOL.get_value();
    buffer.clear();
    buffer
}

/// metaDataPoolPut will put an unused small buffer back into the pool.
pub fn meta_data_pool_put(buffer: Vec<u8>) {
    if buffer.capacity() >= META_DATA_READ_DEFAULT && buffer.capacity() < META_DATA_READ_DEFAULT * 4 {
        META_DATA_POOL.put(buffer);
    }
}

/// readXLMetaNoData will load the metadata, but skip data segments.
/// This should only be used when data is never interesting.
/// If data is not xlv2, it is returned in full.
pub fn read_xl_meta_no_data(source: &mut dyn std::io::Read, size: i64) -> Result<Vec<u8>> {
    let mut initial = size;
    let mut has_full = true;
    if initial > META_DATA_READ_DEFAULT as i64 {
        initial = META_DATA_READ_DEFAULT as i64;
        has_full = false;
    }

    let mut buffer = meta_data_pool_get();
    buffer.resize(initial as usize, 0);
    if let Err(error) = source.read_exact(&mut buffer[..]) {
        return Err(anyhow!("readXLMetaNoData(io.ReadFull): {}", error));
    }
    let mut reader = NoDataReader { buf: buffer, source, has_full, size };
    let (tmp_len, major, minor) = match check_xl2_v1(&reader.buf) {
        Ok((temporary, major, minor)) => (temporary.len(), major, minor),
        Err(_) => {
            reader.read_more(size)?;
            return Ok(reader.buf);
        }
    };
    let tmp_off = reader.buf.len() - tmp_len;
    match (major, minor) {
        (1, 0) => reader.read_more(size)?,
        (1, 1 | 2 | 3) => reader.truncate_after_meta(tmp_off, minor)?,
        (1, _) => return Err(anyhow!("unknown minor metadata version")),
        _ => return Err(anyhow!("unknown major metadata version")),
    }
    Ok(reader.buf)
}

/// decodeXLHeaders returns (versions, headerV, metaV, remaining buffer).
pub fn decode_xl_headers(buffer: &[u8]) -> Result<(usize, u8, u8, &[u8])> {
    let (hdr_ver, buffer) = msgp::read_uint8_bytes(buffer)?;
    let (meta_ver, buffer) = msgp::read_uint8_bytes(buffer)?;
    if hdr_ver > XL_HEADER_VERSION {
        return Err(anyhow!("decodeXLHeaders: Unknown xl header version {}", hdr_ver));
    }
    if meta_ver > XL_META_VERSION {
        return Err(anyhow!("decodeXLHeaders: Unknown xl meta version {}", meta_ver));
    }
    let (versions, buffer) = msgp::read_int_bytes(buffer)?;
    if versions < 0 {
        return Err(anyhow!("decodeXLHeaders: Negative version count {}", versions));
    }
    // Every version is a header and a metadata 'bin' object of at least two bytes each: a larger count cannot be
    // satisfied by the bytes that follow. Go would try to allocate it; here it is a damaged xl.meta (the drive
    // is reported as corrupt for this object, never a panic or an allocation abort).
    if (versions as u64) > (buffer.len() as u64) / 4 {
        return Err(StorageError::FileCorrupt.into());
    }
    Ok((versions as usize, hdr_ver, meta_ver, buffer))
}

/// decodeVersions will decode a number of versions from a buffer
/// and perform a callback for each version in order, newest first.
/// Return StorageError::DoneForNow to stop processing and return nil.
/// Any non-nil error is returned.
pub(crate) fn decode_versions(buffer: &[u8], versions: usize, mut fn_: impl FnMut(usize, &[u8], &[u8]) -> Result<()>) -> Result<()> {
    let mut buffer = buffer;
    for i in 0..versions {
        let (t_hdr, rest) = msgp::read_bytes_zc(buffer)?;
        buffer = rest;
        let (t_meta, rest) = msgp::read_bytes_zc(buffer)?;
        buffer = rest;
        if let Err(error) = fn_(i, t_hdr, t_meta) {
            if error.to_string() == StorageError::DoneForNow.to_string() {
                return Ok(());
            }
            return Err(error);
        }
    }
    Ok(())
}

/// isIndexedMetaV2 returns non-nil result if metadata is indexed.
/// Returns 3x nil if not XLV2 or not indexed.
/// If indexed and unable to parse an error will be returned.
pub fn is_indexed_meta_v2(buffer: &[u8]) -> Result<(Option<XlMetaBuf>, XlMetaInlineData)> {
    let Ok((buffer, major, minor)) = check_xl2_v1(buffer) else {
        return Ok((None, XlMetaInlineData::default()));
    };
    if major != 1 || minor < 3 {
        return Ok((None, XlMetaInlineData::default()));
    }
    let (metadata, buffer) = msgp::read_bytes_zc(buffer)?;
    let buffer = match msgp::read_uint32_bytes(buffer) {
        Ok((crc, nbuf)) => {
            // Read metadata CRC
            let got = xxhash_rust::xxh64::xxh64(metadata, 0) as u32;
            if got != crc {
                // Use the storage sentinel so corruption retains its classification
                // across both local storage and storage RPC.
                return Err(StorageError::FileCorrupt.into());
            }
            nbuf
        }
        Err(error) => {
            return Err(error);
        }
    };
    let mut data = XlMetaInlineData(buffer.to_vec());
    if data.validate().is_err() {
        data.repair();
    }

    Ok((Some(XlMetaBuf(metadata.to_vec())), data))
}

/// Adds the CRC of the metadata that starts at dataOffset as fixed size (5 bytes).
/// Prior to v1.3 this was variable sized.
pub(super) fn append_meta_crc(destination: &mut Vec<u8>, data_offset: usize) {
    let mut crc_bytes = [0xce; 5]; // muint32
    let crc = xxhash_rust::xxh64::xxh64(&destination[data_offset..], 0) as u32;
    crc_bytes[1..].copy_from_slice(&crc.to_be_bytes());
    destination.extend_from_slice(&crc_bytes);
}

/// Whether the marshaled version carries a part index and was compressed with s2.
pub(super) fn has_compressed_part_index(metadata: &[u8]) -> bool {
    bytes_contains(metadata, b"\xa7PartIdx")
        && (bytes_contains(metadata, b"\xbcX-Minio-Internal-compression\xc4\x15klauspost/compress/s2")
            || bytes_contains(metadata, b"\xbdX-S3lite-Internal-compression\xc4\x15klauspost/compress/s2"))
}
