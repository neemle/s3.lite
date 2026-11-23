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
use crate::cmd::storage_datatypes::rename_data_handler_params::RenameDataHandlerParams;

// RenameDataInlineHandlerParams are parameters for RenameDataHandler with a buffer for inline data.
#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct RenameDataInlineHandlerParams {
    #[serde(rename = "p")]
    pub rename_data_handler_params: RenameDataHandlerParams,
}

impl RenameDataInlineHandlerParams {
// Recycle will reuse the memory allocated for the FileInfo data.
    pub fn recycle(&mut self) {
        let file_info = &mut self.rename_data_handler_params.fi;
        if let Some(data) = &file_info.data
            && data.capacity() >= xioutil::SMALL_BLOCK {
                crate::cmd::byte_pool::put_byte_buffer(file_info.data.take().unwrap());
                file_info.data = None;
            }
    }
}
