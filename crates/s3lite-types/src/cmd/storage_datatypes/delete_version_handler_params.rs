use crate::internal::ioutil as xioutil;
use s3lite_time::Timestamp;
use crate::cmd::xl_storage_format_v1::{ErasureInfo, ObjectPartInfo};
use crate::domain::types::last_minute::AccElem;
use crate::reloc::replication::ReplicationState;
use crate::reloc::xl_consts::NULL_VERSION_ID;
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::reloc::erasure::{ERASURE_ALGORITHM, VERSION_PURGE_STATUS_KEY, hash_order};
use crate::reloc::misc::BLOCK_SIZE_V2;
use crate::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use crate::internal::crypto;
use crate::cmd::storage_datatypes::delete_options::DeleteOptions;
use crate::cmd::storage_datatypes::file_info::FileInfo;

// DeleteVersionHandlerParams are parameters for DeleteVersionHandler
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DeleteVersionHandlerParams {
    #[serde(rename = "id")]
    pub disk_id: String,
    #[serde(rename = "v")]
    pub volume: String,
    #[serde(rename = "fp")]
    pub file_path: String,
    #[serde(rename = "fdm")]
    pub force_del_marker: bool,
    #[serde(rename = "do")]
    pub opts: DeleteOptions,
    #[serde(rename = "fi")]
    pub fi: FileInfo,
}
