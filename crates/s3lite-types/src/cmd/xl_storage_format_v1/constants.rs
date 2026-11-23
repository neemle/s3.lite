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

// XL constants.
// XL metadata file carries per object metadata.
pub const XL_STORAGE_FORMAT_FILE_V1: &str = "xl.json";

// constant and shouldn't be changed.
pub const LEGACY_DATA_DIR: &str = "legacy";

// XL metadata constants.
// XL meta version.
pub(crate) const XL_META_VERSION101: &str = "1.0.1";

// XL meta version.
pub(crate) const XL_META_VERSION100: &str = "1.0.0";

// XL meta format string.
pub(crate) const XL_META_FORMAT: &str = "xl";
