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
use crate::cmd::xl_storage_format_v1::constants::{XL_META_FORMAT, XL_META_VERSION100, XL_META_VERSION101};

/// Verifies if the backend format metadata is sane by validating
/// the version string and format style.
pub(crate) fn is_xl_meta_format_valid(version: &str, format: &str) -> bool {
    (version == XL_META_VERSION101 ||
        version == XL_META_VERSION100) &&
        format == XL_META_FORMAT
}

/// Verifies if the backend format metadata is sane by validating
/// the ErasureInfo, i.e. data and parity blocks.
pub(crate) fn is_xl_meta_erasure_info_valid(data: usize, parity: usize) -> bool {
    (data >= parity) && (data > 0)
}
