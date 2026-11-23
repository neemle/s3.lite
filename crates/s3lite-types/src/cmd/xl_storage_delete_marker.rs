//! PORT OF go-src/cmd/xl-storage-delete-marker.go (67 lines)
#![warn(unused_must_use)]
use crate::cmd::storage_datatypes::FileInfo;
use crate::reloc::erasure::{
    TIER_FVID, TIER_FV_MARKER, TIER_SKIP_FVID, VERSION_PURGE_STATUS_KEY, X_SRV_DATA_MOV,
    X_SRV_HEALING,
};
use crate::reloc::replication::{
    REPLICATION_RESET, REPLICATION_STATUS, REPLICATION_TIMESTAMP, REPLICA_STATUS,
    REPLICA_TIMESTAMP, ReplicationState, target_reset_header,
};
use crate::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER;
use s3lite_kernel::domain::kernel::metaprefix::to_logical;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::collections::HashMap;

/// deleteMarkerMetadata preserves the complete stored marker state during
/// healing. The parsed ReplicationState is lossy; even absent raw keys must not
/// be reconstructed from it. Only creation writers without stored metadata
/// use typed state, and never invent timestamps.
pub(crate) fn delete_marker_metadata(file_info: FileInfo) -> HashMap<String, Vec<u8>> {
    let mut meta: HashMap<String, Vec<u8>> = HashMap::with_capacity(file_info.metadata.len());
    for (k, value) in file_info.metadata.iter() {
        if is_transient_marker_key(k) {
            continue;
        }
        meta.insert(k.clone(), value.clone().into_bytes());
    }
    if !meta.is_empty() || file_info.healing() || file_info.data_mov() {
        return meta;
    }
    insert_typed_replication_state(&mut meta, &file_info.replication_state);
    meta
}

/// Keys that describe the healing or data-movement operation itself, or the tier free-version
/// bookkeeping, and so are never copied onto the marker.
fn is_transient_marker_key(key: &str) -> bool {
    let logical = to_logical(key);
    let k_: &str = &logical;
    k_ == X_SRV_HEALING.as_str()
        || k_ == X_SRV_DATA_MOV.as_str()
        || k_ == format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FVID)
        || k_ == format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FV_MARKER)
        || k_ == format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_SKIP_FVID)
}

fn marker_timestamp(ts: &s3lite_time::Timestamp) -> Vec<u8> {
    ts.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true).into_bytes()
}

/// Writes the typed replication state of a creation writer that carries no stored marker metadata.
fn insert_typed_replication_state(metadata: &mut HashMap<String, Vec<u8>>, rs: &ReplicationState) {
    if !rs.replica_status.empty() {
        metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICA_STATUS), rs.replica_status.to_string().into_bytes());
        if !rs.replica_time_stamp.is_zero() {
            let key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICA_TIMESTAMP);
            metadata.insert(key, marker_timestamp(&rs.replica_time_stamp));
        }
    }
    if rs.replication_status_internal != "" {
        metadata.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_STATUS), rs.replication_status_internal.clone().into_bytes());
        if !rs.replication_time_stamp.is_zero() {
            let key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_TIMESTAMP);
            metadata.insert(key, marker_timestamp(&rs.replication_time_stamp));
        }
    }
    if rs.version_purge_status_internal != "" {
        metadata.insert(VERSION_PURGE_STATUS_KEY.to_string(), rs.version_purge_status_internal.clone().into_bytes());
    }
    for (k, value) in rs.reset_statuses_map.iter() {
        let mut k = k.clone();
        if !k.starts_with(&format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, REPLICATION_RESET)) {
            k = target_reset_header(&k);
        }
        metadata.insert(k, value.clone().into_bytes());
    }
}
