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
use crate::cmd::xl_storage_format_v2::constants::{HIGHWAY_HASH, META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID, REED_SOLOMON};
use crate::cmd::xl_storage_format_v2::sys_meta::{has_reserved_prefix_longer_equal_fold, rfc3339_nano, uuid_string};
use crate::cmd::xl_storage_format_v2::xl_meta_v2_delete_marker::XlMetaV2DeleteMarker;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_object::XlMetaV2Object;

/// Empties the part indexes of the parts that are too small to have had one. Returns whether anything changed.
pub(super) fn clear_small_part_indices(o2: &mut XlMetaV2Object) -> bool {
    let mut changed = false;
    let mut clear_field = true;
    for (i, size) in o2.part_actual_sizes.clone().iter().enumerate() {
        if o2.part_indices.len() <= i {
            continue;
        }
        // 8<<20 is current 'compMinIndexSize', but we detach it in case it should change in the future.
        if *size <= 8 << 20 && o2.part_indices[i].len() > 0 {
            changed = true;
            o2.part_indices[i] = Vec::new();
        }
        clear_field = clear_field && o2.part_indices[i].len() == 0;
    }
    // All empty, clear.
    if changed && clear_field {
        o2.part_indices = msgp::Nilable::nil();
    }
    changed
}

/// Verifies the CRC (added in v1.2) that follows the metadata `v` at the start of buf and returns what follows it.
pub(super) fn skip_verified_legacy_crc<'a>(metadata: &[u8], buffer: &'a [u8], minor: u16) -> Result<&'a [u8]> {
    // Read metadata CRC (added in v2)
    let (crc, nbuf) =
        msgp::read_uint32_bytes(buffer).map_err(|error| anyhow!("xlMetaV2.Load version({}), loading CRC: {}", minor, error))?;
    let got = xxhash_rust::xxh64::xxh64(metadata, 0) as u32;
    if got != crc {
        return Err(StorageError::FileCorrupt.into());
    }
    Ok(nbuf)
}

// bytes.Contains
pub(super) fn bytes_contains(haystack: &[u8], n: &[u8]) -> bool {
    haystack.windows(n.len()).any(|window| window == n)
}

/// The key of the inline data of an object version.
pub(super) fn inline_data_key(version_id: [u8; 16]) -> String {
    if version_id == [0u8; 16] { NULL_VERSION_ID.to_string() } else { uuid_string(version_id) }
}

/// The id of the version that a delete of fi targets. A versionId that is explicitly specified as "null" is
/// considered empty, as we do not save the "null" string. But empty also means the version which matches will be
/// purged.
pub(super) fn delete_target_bytes(file_info: &mut FileInfo) -> Result<[u8; 16]> {
    if file_info.version_id == NULL_VERSION_ID {
        file_info.version_id = String::new();
    }
    if file_info.version_id == "" {
        return Ok([0u8; 16]);
    }
    match uuid::Uuid::parse_str(&file_info.version_id) {
        Ok(uuid) => Ok(*uuid.as_bytes()),
        Err(_) => Err(StorageError::FileVersionNotFound.into()),
    }
}

/// Whether the delete only changes the replication or purge state of the matching version.
pub(super) fn needs_version_update(file_info: &FileInfo) -> bool {
    let replica_or_none = file_info.delete_marker_replication_status() == *replication::REPLICA
        || file_info.delete_marker_replication_status().empty();
    if file_info.version_purge_status().empty() && replica_or_none {
        return file_info.mark_deleted;
    }
    // for replication scenario
    let deleted_awaiting_purge = file_info.deleted
        && file_info.version_purge_status() != *replication::VERSION_PURGE_COMPLETE
        && (!file_info.version_purge_status().empty() || file_info.delete_marker_replication_status().empty());
    // object or delete-marker versioned delete is not complete
    let purge_incomplete =
        !file_info.version_purge_status().empty() && file_info.version_purge_status() != *replication::VERSION_PURGE_COMPLETE;
    deleted_awaiting_purge || purge_incomplete
}

/// Records the replication and version purge state of fi on a delete marker.
pub(super) fn set_delete_marker_replication_meta(dm: &mut XlMetaV2DeleteMarker, file_info: &FileInfo) {
    let rs = &file_info.replication_state;
    let reserved = |name: &str| format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, name);
    if !file_info.delete_marker_replication_status().empty() {
        if file_info.delete_marker_replication_status() == *replication::REPLICA {
            dm.meta_sys.insert(reserved(&REPLICA_STATUS), rs.replica_status.to_string().into_bytes());
            dm.meta_sys.insert(reserved(&REPLICA_TIMESTAMP), rfc3339_nano(&rs.replica_time_stamp).into_bytes());
        } else {
            dm.meta_sys.insert(reserved(&REPLICATION_STATUS), rs.replication_status_internal.clone().into_bytes());
            dm.meta_sys.insert(reserved(&REPLICATION_TIMESTAMP), rfc3339_nano(&rs.replication_time_stamp).into_bytes());
        }
    }
    if !file_info.version_purge_status().empty() {
        dm.meta_sys.insert(VERSION_PURGE_STATUS_KEY.to_string(), rs.version_purge_status_internal.clone().into_bytes());
    }
    for (k, value) in rs.reset_statuses_map.iter() {
        dm.meta_sys.insert(k.clone(), msgp::go_string_to_bytes(value).into_owned());
    }
}

/// The 16 bytes of the version id a ToFileInfo asks for; zero for the empty and the "null" id. An id that is
/// not a UUID is logged and means that no such version exists.
pub(super) fn requested_version_bytes(version_id: &str) -> Result<[u8; 16]> {
    if version_id == "" || version_id == NULL_VERSION_ID {
        return Ok([0u8; 16]);
    }
    match uuid::Uuid::parse_str(version_id) {
        Ok(uuid) => Ok(*uuid.as_bytes()),
        Err(_) => {
            storage_log_if(&GLOBAL_CONTEXT, Some(&anyhow!("invalid versionID specified {}", version_id)), &[]);
            Err(StorageError::FileVersionNotFound.into())
        }
    }
}

/// The 16 bytes of a version id; zero for the empty and the "null" id.
pub(super) fn version_id_bytes(version_id: &str) -> Result<[u8; 16]> {
    if version_id == NULL_VERSION_ID {
        return Ok([0u8; 16]);
    }
    Ok(*uuid::Uuid::parse_str(version_id)?.as_bytes())
}

/// Metadata is only updated to new values, existing values stay as is.
pub(super) fn apply_metadata_update(o2: &mut XlMetaV2Object, file_info: &FileInfo) {
    for (k, value) in file_info.metadata.iter() {
        if has_reserved_prefix_longer_equal_fold(k) {
            o2.meta_sys.insert(to_logical(k).into_owned(), msgp::go_string_to_bytes(value).into_owned());
        } else {
            o2.meta_user.insert(k.clone(), value.clone());
        }
    }
    if !file_info.mod_time.is_zero() {
        o2.mod_time = file_info.mod_time.unix_nanos();
    }
}

/// The object version that AddVersion stores for fi (not a delete marker).
pub(super) fn new_object_version(file_info: &FileInfo, uv: [u8; 16], dd: [u8; 16]) -> XlMetaV2Object {
    let mut o2 = XlMetaV2Object {
        version_id: uv,
        data_dir: dd,
        size: file_info.size,
        mod_time: file_info.mod_time.unix_nanos(),
        erasure_algorithm: REED_SOLOMON,
        erasure_m: file_info.erasure.data_blocks,
        erasure_n: file_info.erasure.parity_blocks,
        erasure_block_size: file_info.erasure.block_size,
        erasure_index: file_info.erasure.index,
        bitrot_checksum_algo: HIGHWAY_HASH,
        erasure_dist: vec![0u8; file_info.erasure.distribution.len()],
        part_numbers: vec![0usize; file_info.parts.len()],
        part_e_tags: msgp::Nilable::nil(),
        part_sizes: vec![0i64; file_info.parts.len()],
        part_actual_sizes: msgp::Nilable::new(vec![0i64; file_info.parts.len()]),
        meta_sys: msgp::Nilable::make(),
        meta_user: msgp::Nilable::new(IndexMap::with_capacity(file_info.metadata.len())),
        ..Default::default()
    };
    fill_parts(&mut o2, file_info);
    for i in 0..file_info.erasure.distribution.len() {
        o2.erasure_dist[i] = file_info.erasure.distribution[i] as u8;
    }
    copy_metadata(&mut o2, file_info);
    copy_transition(&mut o2, file_info);
    o2
}

pub(super) fn fill_parts(o2: &mut XlMetaV2Object, file_info: &FileInfo) {
    // Only add etags if any.
    if file_info.parts.iter().any(|part| part.e_tag != "") {
        o2.part_e_tags = msgp::Nilable::new(vec![String::new(); file_info.parts.len()]);
    }
    // Only add indices if any.
    if file_info.parts.iter().any(|part| part.index.len() > 0) {
        o2.part_indices = msgp::Nilable::new(vec![Vec::new(); file_info.parts.len()]);
    }

    for i in 0..file_info.parts.len() {
        o2.part_sizes[i] = file_info.parts[i].size;
        if o2.part_e_tags.len() > 0 && file_info.parts[i].e_tag != "" {
            o2.part_e_tags[i] = file_info.parts[i].e_tag.clone();
        }
        o2.part_numbers[i] = file_info.parts[i].number;
        o2.part_actual_sizes[i] = file_info.parts[i].actual_size;
        if o2.part_indices.len() > i {
            o2.part_indices[i] = file_info.parts[i].index.clone();
        }
    }
}

fn copy_metadata(o2: &mut XlMetaV2Object, file_info: &FileInfo) {
    let tier_fvid_key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FVID);
    let tier_fv_marker_key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FV_MARKER);
    for (k, value) in file_info.metadata.iter() {
        if !has_reserved_prefix_longer_equal_fold(k) {
            o2.meta_user.insert(k.clone(), value.clone());
            continue;
        }
        // Skip tierFVID, tierFVMarker keys; it's used
        // only for creating free-version.
        // Also skip xSrvHealing, xSrvDataMov as used only in RenameData
        let logical = to_logical(k);
        let skipped = [tier_fvid_key.as_str(), tier_fv_marker_key.as_str(), X_SRV_HEALING.as_str(), X_SRV_DATA_MOV.as_str()];
        if skipped.contains(&&*logical) {
            continue;
        }

        o2.meta_sys.insert(logical.into_owned(), msgp::go_string_to_bytes(value).into_owned());
    }
}

/// Records the tiering state and the checksum of fi in the system metadata.
fn copy_transition(o2: &mut XlMetaV2Object, file_info: &FileInfo) {
    let tier_fields = [
        (&META_TIER_STATUS, &file_info.transition_status),
        (&META_TIER_OBJ_NAME, &file_info.transitioned_obj_name),
        (&META_TIER_VERSION_ID, &file_info.transition_version_id),
        (&META_TIER_NAME, &file_info.transition_tier),
    ];
    for (key, value) in tier_fields {
        if value != "" {
            o2.meta_sys.insert(key.to_string(), value.clone().into_bytes());
        }
    }
    if let Some(cs) = &file_info.checksum
        && cs.len() > 0
    {
        o2.meta_sys.insert(format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, "crc"), cs.clone());
    }
}
