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
use crate::cmd::xl_storage_format_v1::checksum_info_json::ChecksumInfoJSON;

/// ChecksumInfo - carries checksums of individual scattered parts per disk.
#[derive(Clone, Debug, Default)]
pub struct ChecksumInfo {
    pub part_number: usize,
    pub algorithm: BitrotAlgorithm,
    pub hash: Vec<u8>,
}

impl ChecksumInfo {
/// UnmarshalJSON - custom checksum info unmarshaller
    pub fn unmarshal_json(&mut self, data: &[u8]) -> Result<()> {
        let info: ChecksumInfoJSON = serde_json::from_slice(data)?;
        self.set_from_json(info)
    }

/// The checksum that its JSON form describes.
    fn set_from_json(&mut self, info: ChecksumInfoJSON) -> Result<()> {
        let checksum_info = self;
        let sum = hex::decode(&info.hash)?;
        checksum_info.algorithm = bitrot_algorithm_from_string(&info.algorithm);
        checksum_info.hash = sum;
        // fmt.Sscanf(info.Name, "part.%d", &c.PartNumber)
        match info.name.strip_prefix("part.") {
            Some(n) => {
                checksum_info.part_number = n.parse::<usize>()?;
            }
            None => {
                return Err(anyhow::anyhow!("input does not match format"));
            }
        }

        if !checksum_info.algorithm.available() {
            internal_log_if(&GLOBAL_CONTEXT, Error::from(StorageError::BitrotHashAlgoInvalid), &[]);
            return Err(StorageError::BitrotHashAlgoInvalid.into());
        }
        Ok(())
    }
}

impl Serialize for ChecksumInfo {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let info = ChecksumInfoJSON {
            name: format!("part.{}", self.part_number),
            algorithm: self.algorithm.string(),
            hash: hex::encode(&self.hash),
        };
        info.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ChecksumInfo {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let info = ChecksumInfoJSON::deserialize(deserializer)?;
        let mut checksum_info = ChecksumInfo::default();
        checksum_info.set_from_json(info).map_err(|error| serde::de::Error::custom(error.to_string()))?;
        Ok(checksum_info)
    }
}
