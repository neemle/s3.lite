use crate::cmd::storage_datatypes::FileInfo;
use crate::cmd::xl_storage_format_utils::hash_deterministic_string;
use crate::cmd::xl_storage_format_v2::{meta_data_pool_get, meta_data_pool_put};
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::cmd::xl_storage_format_v1::xl_meta::{is_xl_meta_erasure_info_valid, is_xl_meta_format_valid};
use crate::cmd::xl_storage_format_v1::XlMetaV1ObjectSrv;
use crate::cmd::xl_storage_format_v1::StatInfo;
use crate::cmd::xl_storage_format_v1::XL_V1_SECTION_JSON;
use crate::cmd::xl_storage_format_v1::ErasureInfo;
use crate::cmd::xl_storage_format_v1::ObjectPartInfo;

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
    #[serde(flatten, with = "server_section")]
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

/// The server section of an `xl.json` document: the member named after the vendor ([`XL_V1_SECTION_JSON`]).
mod server_section {
    use super::{XL_V1_SECTION_JSON, XlMetaV1ObjectSrv};
    use serde::de::{Deserialize, Deserializer, Error};
    use serde::ser::Serializer;

    pub(super) fn serialize<S: Serializer>(section: &XlMetaV1ObjectSrv, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(std::iter::once((XL_V1_SECTION_JSON.text(), section)))
    }

    /// Reads the members no other field of the document took.
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<XlMetaV1ObjectSrv, D::Error> {
        serde_json::Map::<String, serde_json::Value>::deserialize(deserializer).and_then(|mut members| match members.remove(XL_V1_SECTION_JSON.text()) {
            Some(section) => serde_json::from_value(section).map_err(D::Error::custom),
            None => Ok(XlMetaV1ObjectSrv::default()),
        })
    }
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
