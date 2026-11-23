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
use crate::cmd::storage_datatypes::base_options::BaseOptions;

//msgp:clearomitted

//go:generate msgp -file=$GOFILE

// DeleteOptions represents the disk level delete options available for the APIs
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct DeleteOptions {
    #[serde(flatten)]
    pub base_options: BaseOptions,
    #[serde(rename = "r")]
    pub recursive: bool,
    #[serde(rename = "i")]
    pub immediate: bool,
    #[serde(rename = "u")]
    pub undo_write: bool,
    // OldDataDir of the previous object
    #[serde(rename = "o", default, skip_serializing_if = "String::is_empty")]
    pub old_data_dir: String, // old data dir used only when to revert a rename()
}
