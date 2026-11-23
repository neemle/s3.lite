use crate::internal::ioutil as xioutil;
use serde::{Deserialize, Serialize};
use crate::cmd::storage_datatypes::RenameDataHandlerParams;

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
