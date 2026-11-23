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
use crate::cmd::xl_storage_format_v2::constants::{META_TIER_NAME, META_TIER_OBJ_NAME, META_TIER_VERSION_ID};
use crate::cmd::xl_storage_format_v2::sys_meta::{meta_data_pool_get, meta_data_pool_put, sys_string, time_unix_nano, uuid_string};

/// xlMetaV2DeleteMarker defines the data struct for the delete marker journal type.
/// The msgp codec lives in xl_storage_format_v2_gen.rs (serde is intentionally not used: the wire
/// format needs bin ids, nil-aware maps and signed int markers).
#[derive(Clone, Debug, Default)]
pub struct XlMetaV2DeleteMarker {
    pub version_id: [u8; 16], // Version ID for delete marker (msg "ID")
    pub mod_time: i64, // Object delete marker modified time (msg "MTime")
    // Delete marker internal metadata (msg "MetaSys", omitted when nil). Insertion ordered so a
    // decoded map re-encodes byte-identically.
    pub meta_sys: msgp::Nilable<IndexMap<String, Vec<u8>>>,
}

impl XlMetaV2DeleteMarker {
pub fn to_file_info(&self, volume: &str, path: &str) -> FileInfo {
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
            mod_time: time_unix_nano(j.mod_time),
            version_id: version_id,
            deleted: true,
            ..Default::default()
        };
        file_info.metadata = HashMap::with_capacity(j.meta_sys.len());
        let mut sys: HashMap<String, Vec<u8>> = HashMap::with_capacity(j.meta_sys.len());
        for (k, value) in j.meta_sys.iter() {
            let logical = to_logical(k).into_owned();
            file_info.metadata.insert(logical.clone(), msgp::go_string_from_bytes(value));
            sys.insert(logical, value.clone());
        }

        file_info.replication_state = get_internal_replication_state(&sys);
        if j.free_version() {
            file_info.set_tier_free_version();
            file_info.transition_tier = sys_string(&j.meta_sys, META_TIER_NAME.as_str());
            file_info.transitioned_obj_name = sys_string(&j.meta_sys, META_TIER_OBJ_NAME.as_str());
            file_info.transition_version_id = sys_string(&j.meta_sys, META_TIER_VERSION_ID.as_str());
        }

        file_info
    }

/// Signature will return a signature that is expected to be the same across all disks.
    pub fn signature(&self) -> [u8; 4] {
        let j = self;
        // Shallow copy
        let mut copy = j.clone();

        // Marshal metadata
        let mut crc = hash_deterministic_bytes(copy.meta_sys.iter());
        copy.meta_sys = msgp::Nilable::nil();
        let bytes = copy.encode_msg(meta_data_pool_get());
        crc ^= xxhash_rust::xxh64::xxh64(&bytes, 0);
        meta_data_pool_put(bytes);

        // Combine upper and lower part
        let temporary: [u8; 4] = ((crc ^ (crc >> 32)) as u32).to_le_bytes();
        temporary
    }
}
