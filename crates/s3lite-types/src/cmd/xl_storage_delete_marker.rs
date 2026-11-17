//! PORT OF go-src/cmd/xl-storage-delete-marker.go (67 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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
        let logical = to_logical(k);
        let k_: &str = &logical;
        if k_ == xSrvHealing.as_str()
            || k_ == xSrvDataMov.as_str()
            || k_ == format!("{}{}", ReservedMetadataPrefixLower, tierFVID)
            || k_ == format!("{}{}", ReservedMetadataPrefixLower, tierFVMarker)
            || k_ == format!("{}{}", ReservedMetadataPrefixLower, tierSkipFVID)
        {
            continue;
        }
        meta.insert(k.clone(), v.clone().into_bytes());
    }
    if meta.len() != 0 || fi.Healing() || fi.DataMov() {
        return meta;
    }
    let rs = &fi.ReplicationState;
    if !rs.ReplicaStatus.Empty() {
        meta.insert(format!("{}{}", ReservedMetadataPrefixLower, ReplicaStatus), rs.ReplicaStatus.to_string().into_bytes());
        if !rs.ReplicaTimeStamp.is_zero() {
            meta.insert(format!("{}{}", ReservedMetadataPrefixLower, ReplicaTimestamp), rs.ReplicaTimeStamp.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true).into_bytes());
        }
    }
    if rs.ReplicationStatusInternal != "" {
        meta.insert(format!("{}{}", ReservedMetadataPrefixLower, ReplicationStatus), rs.ReplicationStatusInternal.clone().into_bytes());
        if !rs.ReplicationTimeStamp.is_zero() {
            meta.insert(format!("{}{}", ReservedMetadataPrefixLower, ReplicationTimestamp), rs.ReplicationTimeStamp.with_timezone(&chrono::Utc).to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true).into_bytes());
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
    meta
}
