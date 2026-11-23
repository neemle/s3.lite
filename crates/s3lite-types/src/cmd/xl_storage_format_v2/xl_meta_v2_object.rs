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
use crate::cmd::xl_storage_format_v2::constants::{META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_STATUS, META_TIER_VERSION_ID};
use crate::cmd::xl_storage_format_v2::sys_meta::{is_free_version_bookkeeping_key, meta_data_pool_get, meta_data_pool_put, sys_get, sys_has, time_unix_nano, uuid_string};
use crate::cmd::xl_storage_format_v2::bytes_version::fill_parts;
use crate::cmd::xl_storage_format_v2::erasure_algo::ErasureAlgo;
use crate::cmd::xl_storage_format_v2::checksum_algo::ChecksumAlgo;

/// xlMetaV2Object defines the data struct for object journal type
#[derive(Clone, Debug, Default)]
pub struct XlMetaV2Object {
    pub version_id: [u8; 16], // Version ID (msg "ID")
    pub data_dir: [u8; 16], // Data dir ID (msg "DDir")
    pub erasure_algorithm: ErasureAlgo, // Erasure coding algorithm (msg "EcAlgo")
    pub erasure_m: usize, // Erasure data blocks (msg "EcM")
    pub erasure_n: usize, // Erasure parity blocks (msg "EcN")
    pub erasure_block_size: i64, // Erasure block size (msg "EcBSize")
    pub erasure_index: usize, // Erasure disk index (msg "EcIndex")
    pub erasure_dist: Vec<u8>, // Erasure distribution (msg "EcDist"; array of uint8, not bin)
    pub bitrot_checksum_algo: ChecksumAlgo, // Bitrot checksum algo (msg "CSumAlgo")
    pub part_numbers: Vec<usize>, // Part Numbers (msg "PartNums")
    pub part_e_tags: msgp::Nilable<Vec<String>>, // Part ETags (allownil)
    pub part_sizes: Vec<i64>, // Part Sizes
    pub part_actual_sizes: msgp::Nilable<Vec<i64>>, // Part ActualSizes (compression) (allownil, msg "PartASizes")
    pub part_indices: msgp::Nilable<Vec<Vec<u8>>>, // Part Indexes (compression) (omitted when nil, msg "PartIdx")
    pub size: i64, // Object version size
    pub mod_time: i64, // Object version modified time (msg "MTime")
    pub meta_sys: msgp::Nilable<IndexMap<String, Vec<u8>>>, // Object version internal metadata (allownil)
    pub meta_user: msgp::Nilable<IndexMap<String, String>>, // Object version metadata set by user (allownil, msg "MetaUsr")
}

impl XlMetaV2Object {
/// UsesDataDir returns true if this object version uses its data directory for
    /// its contents and false otherwise.
    pub(crate) fn uses_data_dir(&self) -> bool {
        let j = self;
        // Skip if this version is not transitioned, i.e it uses its data directory.
        if sys_get(&j.meta_sys, META_TIER_STATUS.as_str()).map(std::vec::Vec::as_slice).unwrap_or(&[]) != lifecycle::TRANSITION_COMPLETE.as_bytes() {
            return true;
        }

        // Check if this transitioned object has been restored on disk.
        is_restored_object_on_disk(&j.meta_user.iter().map(|(k, value)| (k.clone(), value.clone())).collect())
    }

/// InlineData returns whether inline data has been set.
    /// Note that false does not mean there is no inline data,
    /// only that it is unlikely.
    pub fn inline_data(&self) -> bool {
        let j = self;
        sys_has(&j.meta_sys, &format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, "inline-data"))
    }

pub(crate) fn reset_inline_data(&mut self) {
        let j = self;
        let key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, "inline-data");
        j.meta_sys.swap_remove(&key);
        j.meta_sys.swap_remove(&*MetaPrefix::Upstream.to_stored(&key));
    }
}

impl XlMetaV2Object {
pub(crate) fn set_transition(&mut self, file_info: &FileInfo) {
        let j = self;
        j.meta_sys.insert(META_TIER_STATUS.clone(), file_info.transition_status.clone().into_bytes());
        j.meta_sys.insert(META_TIER_OBJ_NAME.clone(), file_info.transitioned_obj_name.clone().into_bytes());
        j.meta_sys.insert(META_TIER_VERSION_ID.clone(), file_info.transition_version_id.clone().into_bytes());
        j.meta_sys.insert(META_TIER_NAME.clone(), file_info.transition_tier.clone().into_bytes());
    }

pub(crate) fn remove_restore_hdrs(&mut self) {
        let j = self;
        j.meta_user.swap_remove(xhttp::AMZ_RESTORE);
        j.meta_user.swap_remove(xhttp::AMZ_RESTORE_EXPIRY_DAYS);
        j.meta_user.swap_remove(xhttp::AMZ_RESTORE_REQUEST_DATE);
    }

/// Signature will return a signature that is expected to be the same across all disks.
    pub fn signature(&self) -> [u8; 4] {
        let j = self;
        // Shallow copy
        let mut copy = j.clone();
        // Zero fields that will vary across disks
        copy.erasure_index = 0;

        // Nil 0 size allownil, so we don't differentiate between nil and 0 len.
        let mut all_empty = true;
        for tag in copy.part_e_tags.iter() {
            if tag.len() != 0 {
                all_empty = false;
                break;
            }
        }
        if all_empty {
            copy.part_e_tags = msgp::Nilable::nil();
        }
        if copy.part_actual_sizes.len() == 0 {
            copy.part_actual_sizes = msgp::Nilable::nil();
        }

        // Get a 64 bit CRC
        let mut crc = hash_deterministic_string(copy.meta_user.iter());
        crc ^= hash_deterministic_bytes(copy.meta_sys.iter());

        // Nil fields.
        copy.meta_sys = msgp::Nilable::nil();
        copy.meta_user = msgp::Nilable::nil();

        let bytes = copy.encode_msg(meta_data_pool_get());
        crc ^= xxhash_rust::xxh64::xxh64(&bytes, 0);
        meta_data_pool_put(bytes);

        // Combine upper and lower part
        let temporary: [u8; 4] = ((crc ^ (crc >> 32)) as u32).to_le_bytes();
        temporary
    }

pub fn to_file_info(&self, volume: &str, path: &str, all_parts: bool) -> FileInfo {
        let j = self;
        let mut version_id = String::new();
        let uv = [0u8; 16];
        // check if the version is not "null"
        if j.version_id != uv {
            version_id = uuid_string(j.version_id);
        }
        let mut file_info = FileInfo {
            volume: volume.to_string(),
            name: path.to_string(),
            size: j.size,
            mod_time: time_unix_nano(j.mod_time),
            version_id: version_id,
            ..Default::default()
        };
        if all_parts {
            j.fill_parts(&mut file_info);
        }

        // fi.Erasure.Checksums - is left empty since we do not have any
        // whole checksums for many years now, no need to allocate.

        file_info.metadata = HashMap::with_capacity(j.meta_user.len() + j.meta_sys.len());
        j.copy_user_metadata(&mut file_info);
        j.copy_sys_metadata(&mut file_info);
        file_info.replication_state = parse_internal_replication_state(&file_info.metadata);
        file_info.deleted = !file_info.version_purge_status().empty();
        let repl_status = file_info.replication_state.composite_replication_status();
        if repl_status.to_string() != "" {
            file_info.metadata.insert(xhttp::AMZ_BUCKET_REPLICATION_STATUS.to_string(), repl_status.to_string());
        }
        j.fill_erasure(&mut file_info);
        file_info.data_dir = uuid_string(j.data_dir);
        j.fill_transition(&mut file_info);
        file_info
    }

pub(super) fn fill_parts(&self, file_info: &mut FileInfo) {
        let j = self;
        file_info.parts = vec![ObjectPartInfo::default(); j.part_numbers.len()];
        for i in 0..file_info.parts.len() {
            file_info.parts[i].number = j.part_numbers[i];
            file_info.parts[i].size = j.part_sizes[i];
            if j.part_e_tags.len() == file_info.parts.len() {
                file_info.parts[i].e_tag = j.part_e_tags[i].clone();
            }
            file_info.parts[i].actual_size = j.part_actual_sizes[i];
            if j.part_indices.len() == file_info.parts.len() {
                file_info.parts[i].index = j.part_indices[i].clone();
            }
        }
    }

fn copy_user_metadata(&self, file_info: &mut FileInfo) {
        for (k, value) in self.meta_user.iter() {
            // https://github.com/google/security-research/security/advisories/GHSA-76wf-9vgp-pj7w
            if equals(k, &[xhttp::AMZ_META_UNENCRYPTED_CONTENT_LENGTH, xhttp::AMZ_META_UNENCRYPTED_CONTENT_MD5]) {
                continue;
            }
            if equals(k, &["x-amz-storage-class"]) && value == storageclass::STANDARD {
                continue;
            }

            file_info.metadata.insert(k.clone(), value.clone());
        }
    }

fn copy_sys_metadata(&self, file_info: &mut FileInfo) {
        let tier_fvid_key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FVID);
        let tier_fv_marker_key = format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, TIER_FV_MARKER);
        for (k, value) in self.meta_sys.iter() {
            // Make sure we skip free-version-id, similar to AddVersion(); tierFVID and tierFVMarker
            // are used only for creating free-version.
            if is_free_version_bookkeeping_key(k, &tier_fvid_key, &tier_fv_marker_key) {
                continue;
            }
            if equals(k, &["x-amz-storage-class"]) && String::from_utf8_lossy(value) == storageclass::STANDARD {
                continue;
            }
            if has_internal_prefix(k) {
                file_info.metadata.insert(to_logical(k).into_owned(), msgp::go_string_from_bytes(value));
            }
        }
    }

fn fill_erasure(&self, file_info: &mut FileInfo) {
        let j = self;
        file_info.erasure.algorithm = j.erasure_algorithm.string();
        file_info.erasure.index = j.erasure_index;
        file_info.erasure.block_size = j.erasure_block_size;
        file_info.erasure.data_blocks = j.erasure_m;
        file_info.erasure.parity_blocks = j.erasure_n;
        file_info.erasure.distribution = j.erasure_dist.iter().map(|&index| index as usize).collect();
    }

fn fill_transition(&self, file_info: &mut FileInfo) {
        let tier_fields = [
            (META_TIER_STATUS.as_str(), &mut file_info.transition_status),
            (META_TIER_OBJ_NAME.as_str(), &mut file_info.transitioned_obj_name),
            (META_TIER_VERSION_ID.as_str(), &mut file_info.transition_version_id),
            (META_TIER_NAME.as_str(), &mut file_info.transition_tier),
        ];
        for (key, field) in tier_fields {
            if let Some(value) = sys_get(&self.meta_sys, key) {
                *field = String::from_utf8_lossy(value).to_string();
            }
        }
        if let Some(crcs) = sys_get(&self.meta_sys, &format!("{}{}", RESERVED_METADATA_PREFIX_LOWER, "crc"))
            && crcs.len() > 0
        {
            file_info.checksum = Some(crcs.clone());
        }
    }
}
