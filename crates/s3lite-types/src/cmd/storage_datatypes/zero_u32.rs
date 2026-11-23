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
use crate::cmd::storage_datatypes::file_info::FileInfo;
use crate::cmd::storage_datatypes::rename_data_handler_params::RenameDataHandlerParams;
use crate::cmd::storage_datatypes::rename_data_inline_handler_params::RenameDataInlineHandlerParams;

pub(super) fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

// newFileInfo - initializes new FileInfo, allocates a fresh erasure info.
pub fn new_file_info(object: &str, data_blocks: isize, parity_blocks: isize) -> FileInfo {
    let mut file_info = FileInfo::default();
    file_info.erasure = ErasureInfo {
        algorithm: ERASURE_ALGORITHM.to_string(),
        data_blocks: data_blocks as usize,
        parity_blocks: parity_blocks as usize,
        block_size: BLOCK_SIZE_V2,
        distribution: hash_order(object, (data_blocks + parity_blocks) as i64),
        ..Default::default()
    };
    file_info
}

pub fn new_rename_data_inline_handler_params() -> Box<RenameDataInlineHandlerParams> {
    let buffer = crate::cmd::byte_pool::get_byte_buffer_cap(32 + (16 << 10));
    let mut file_info = FileInfo::default();
    file_info.data = Some(buffer[..0].to_vec());
    Box::new(RenameDataInlineHandlerParams {
        rename_data_handler_params: RenameDataHandlerParams { fi: file_info, ..Default::default() },
    })
}
