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

pub const CHECK_PART_UNKNOWN: i32 = 0;

// Changing the order can cause a data loss
// when running two nodes with incompatible versions
pub const CHECK_PART_SUCCESS: i32 = 1;

pub const CHECK_PART_DISK_NOT_FOUND: i32 = 2;

pub const CHECK_PART_VOLUME_NOT_FOUND: i32 = 3;

pub const CHECK_PART_FILE_NOT_FOUND: i32 = 4;

pub const CHECK_PART_FILE_CORRUPT: i32 = 5;
