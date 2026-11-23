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

// VolInfo - represents volume stat information.
// The above means that any added/deleted fields are incompatible.
//
//msgp:tuple VolInfo
// TODO(port): msgp tuple encoding
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct VolInfo {
    // Name of the volume.
    #[serde(rename = "Name")]
    pub name: String,

    // Date and time when the volume was created.
    #[serde(rename = "Created")]
    pub created: Timestamp,

    // total VolInfo counts
    #[serde(skip)]
    pub count: isize,

    // Date and time when the volume was deleted, if Deleted
    #[serde(rename = "Deleted")]
    pub deleted: Timestamp,
}
