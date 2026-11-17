//! PORT OF go-src/cmd/xl-storage-delete-marker.go (67 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::collections::HashMap;

/// deleteMarkerMetadata preserves the complete stored marker state during
/// healing. The parsed ReplicationState is lossy; even absent raw keys must not
/// be reconstructed from it. Only creation writers without stored metadata
/// use typed state, and never invent timestamps.
pub fn deleteMarkerMetadata(fi: FileInfo) -> HashMap<String, Vec<u8>> {
    let mut meta: HashMap<String, Vec<u8>> = HashMap::with_capacity(fi.Metadata.len());
    for (k, v) in fi.Metadata.iter() {
        if is_transient_marker_key(k) {
            continue;
        }
        meta.insert(k.clone(), v.clone().into_bytes());
    }
    if !meta.is_empty() || fi.Healing() || fi.DataMov() {
        return meta;
    }
    insert_typed_replication_state(&mut meta, &fi.ReplicationState);
    meta
}

/// Keys that describe the healing or data-movement operation itself, or the tier free-version
/// bookkeeping, and so are never copied onto the marker.
fn is_transient_marker_key(key: &str) -> bool {
    let logical = to_logical(key);
    let k_: &str = &logical;
    k_ == xSrvHealing.as_str()
        || k_ == xSrvDataMov.as_str()
        || k_ == format!("{}{}", ReservedMetadataPrefixLower, tierFVID)
        || k_ == format!("{}{}", ReservedMetadataPrefixLower, tierFVMarker)
        || k_ == format!("{}{}", ReservedMetadataPrefixLower, tierSkipFVID)
}

fn marker_timestamp(ts: &s3lite_time::Timestamp) -> Vec<u8> {
    ts.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true).into_bytes()
}

/// Writes the typed replication state of a creation writer that carries no stored marker metadata.
fn insert_typed_replication_state(meta: &mut HashMap<String, Vec<u8>>, rs: &ReplicationState) {
    if !rs.ReplicaStatus.Empty() {
        meta.insert(format!("{}{}", ReservedMetadataPrefixLower, ReplicaStatus), rs.ReplicaStatus.to_string().into_bytes());
        if !rs.ReplicaTimeStamp.is_zero() {
            let key = format!("{}{}", ReservedMetadataPrefixLower, ReplicaTimestamp);
            meta.insert(key, marker_timestamp(&rs.ReplicaTimeStamp));
        }
    }
    if rs.ReplicationStatusInternal != "" {
        meta.insert(format!("{}{}", ReservedMetadataPrefixLower, ReplicationStatus), rs.ReplicationStatusInternal.clone().into_bytes());
        if !rs.ReplicationTimeStamp.is_zero() {
            let key = format!("{}{}", ReservedMetadataPrefixLower, ReplicationTimestamp);
            meta.insert(key, marker_timestamp(&rs.ReplicationTimeStamp));
        }
    }
    if rs.VersionPurgeStatusInternal != "" {
        meta.insert(VersionPurgeStatusKey.to_string(), rs.VersionPurgeStatusInternal.clone().into_bytes());
    }
    for (k, v) in rs.ResetStatusesMap.iter() {
        let mut k = k.clone();
        if !k.starts_with(&format!("{}{}", ReservedMetadataPrefixLower, ReplicationReset)) {
            k = targetResetHeader(&k);
        }
        meta.insert(k, v.clone().into_bytes());
    }
}
