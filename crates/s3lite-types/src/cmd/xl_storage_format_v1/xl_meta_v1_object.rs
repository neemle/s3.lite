use s3lite_time::Timestamp;
use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::storage_errors::StorageError;
use crate::cmd::subsys_log::internal_log_if;
use crate::cmd::xl_storage_format_utils::hash_deterministic_string;
use crate::cmd::xl_storage_format_v2::{meta_data_pool_get, meta_data_pool_put};
use crate::prelude::{Error, Result};
use crate::reloc::erasure::{
    BLAKE2B512, BitrotAlgorithm, DEFAULT_BITROT_ALGORITHM, HIGHWAY_HASH256, HIGHWAY_HASH256_S,
    SHA256, bitrot_algorithm_from_string,
};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use crate::cmd::xl_storage_format_v1::xl_meta::{is_xl_meta_erasure_info_valid, is_xl_meta_format_valid};
use crate::cmd::xl_storage_format_v1::xl_meta_v1_object_srv::XlMetaV1ObjectSrv;
use crate::cmd::xl_storage_format_v1::stat_info::StatInfo;
use crate::cmd::xl_storage_format_v1::erasure_info::ErasureInfo;
use crate::cmd::xl_storage_format_v1::object_part_info::ObjectPartInfo;

impl XlMetaV1Object {
/// Valid - tells us if the format is sane by validating
    /// format version and erasure coding information.
    pub fn valid(&self) -> bool {
        let xl_meta_v1_object = self;
        is_xl_meta_format_valid(&xl_meta_v1_object.version, &xl_meta_v1_object.format) &&
            is_xl_meta_erasure_info_valid(xl_meta_v1_object.erasure.data_blocks, xl_meta_v1_object.erasure.parity_blocks)
    }
}

/// A xlMetaV1Object represents `xl.meta` metadata header.
// Go's json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
#[serde(rename = "xlMetaV1Object")]
pub struct XlMetaV1Object {
    #[serde(rename = "version")]
    pub version: String, // Version of the current `xl.meta`.
    #[serde(rename = "format")]
    pub format: String, // Format of the current `xl.meta`.
    #[serde(rename = "stat")]
    pub stat: StatInfo, // Stat of the current object `xl.meta`.
    // Erasure coded info for the current object `xl.meta`.
    #[serde(rename = "erasure")]
    pub erasure: ErasureInfo,
    // s3.lite release tag for current object `xl.meta`.
    #[serde(rename = "minio")]
    pub srv: XlMetaV1ObjectSrv,
    // Metadata map for current object `xl.meta`.
    #[serde(rename = "meta", default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<HashMap<String, String>>,
    // Captures all the individual object `xl.meta`.
    #[serde(rename = "parts", default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ObjectPartInfo>,

    // Dummy values used for legacy use cases.
    #[serde(rename = "versionId", default, skip_serializing_if = "String::is_empty")]
    pub version_id: String,
    #[serde(rename = "dataDir", default, skip_serializing_if = "String::is_empty")]
    pub data_dir: String, // always points to "legacy"
}

impl XlMetaV1Object {
/// The FileInfo of an object that is valid.
    pub(crate) fn file_info(&self, volume: &str, path: &str) -> FileInfo {
        let xl_meta_v1_object = self;
        FileInfo {
            volume: volume.to_string(),
            name: path.to_string(),
            mod_time: xl_meta_v1_object.stat.mod_time.clone(),
            size: xl_meta_v1_object.stat.size,
            metadata: xl_meta_v1_object.logical_meta(),
            parts: xl_meta_v1_object.parts.clone(),
            erasure: xl_meta_v1_object.erasure.clone(),
            version_id: xl_meta_v1_object.version_id.clone(),
            data_dir: xl_meta_v1_object.data_dir.clone(),
            xlv1: true,
            num_versions: 1,
            ..Default::default()
        }
    }

/// Signature will return a signature that is expected to be the same across all disks.
    pub fn signature(&self) -> [u8; 4] {
        let xl_meta_v1_object = self;
        // Shallow copy
        let mut copy = xl_meta_v1_object.clone();
        // Zero unimportant fields
        copy.erasure.index = 0;
        copy.srv.release = String::new();
        let mut crc = hash_deterministic_string(copy.meta.iter().flatten());
        copy.meta = None;

        let bytes = copy.encode_msg(meta_data_pool_get());
        crc ^= xxhash_rust::xxh64::xxh64(&bytes, 0);
        meta_data_pool_put(bytes);

        // Combine upper and lower part
        let temporary: [u8; 4] = ((crc ^ (crc >> 32)) as u32).to_le_bytes();
        temporary
    }
}
