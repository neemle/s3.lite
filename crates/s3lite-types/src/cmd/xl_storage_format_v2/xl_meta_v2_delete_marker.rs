use s3lite_msgp as msgp;
use s3lite_kernel::domain::kernel::metaprefix::to_logical;
use indexmap::IndexMap;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::xl_storage_format_utils::hash_deterministic_bytes;
use crate::reloc::misc::get_internal_replication_state;
use std::collections::HashMap;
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
            file_info.metadata.insert(logical.clone(), msgp::wire_string_from_bytes(value));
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
