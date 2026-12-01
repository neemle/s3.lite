//! PORT OF go-src/cmd/storage-rest-client.go (973 lines)

#![warn(unused_must_use)]

macro_rules! msgp_type {
    ($($t:ty),* $(,)?) => {
        $(
            impl MsgpType for $t {
                fn msgp_marshal(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
                    self.marshal_msg(bytes)
                }
                fn msgp_unmarshal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
                    self.unmarshal_msg(bytes)
                }
            }
        )*
    };
}

mod constants;
mod storage_resp_body;
mod sync_req_body;
mod restore_msgp;
mod storage_erase;
mod cancel_func;
mod storage_rest_client;
mod storage_rest_client_is_get;
mod storage_rest_client_write_update;
mod storage_rest_client_read;
mod storage_rest_client_read_rename;
mod rest_req;
mod msgp_reader;
mod msgp_type;
mod values;
#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod grid_tests;

pub use constants::{
    STORAGE_CHECK_PARTS_RPC, STORAGE_DELETE_FILE_RPC, STORAGE_DELETE_VERSION_RPC,
    STORAGE_DISK_INFO_RPC, STORAGE_LIST_DIR_RPC, STORAGE_NS_SCANNER_RPC, STORAGE_READ_ALL_RPC,
    STORAGE_READ_VERSION_RPC, STORAGE_READ_XLRPC, STORAGE_RENAME_DATA_INLINE_RPC,
    STORAGE_RENAME_DATA_RPC, STORAGE_RENAME_FILE_RPC, STORAGE_RENAME_PART_RPC,
    STORAGE_STAT_VOL_RPC, STORAGE_UPDATE_METADATA_RPC, STORAGE_WRITE_ALL_RPC,
    STORAGE_WRITE_METADATA_RPC,
};
pub(crate) use storage_resp_body::StorageRespBody;
pub(crate) use sync_req_body::SyncReqBody;
pub use restore_msgp::{
    is_network_error, msgp_decode, msgp_decode_bytes, msgp_marshal, storage_errors_is,
    to_storage_err,
};
pub(crate) use restore_msgp::wait_for_http_response;
pub use storage_erase::new_storage_rest_client;
pub(crate) use storage_erase::{erase_reader_lifetime, erase_writer_lifetime};
pub(crate) use cancel_func::CancelFunc;
pub use storage_rest_client::StorageRESTClient;
pub use rest_req::RestReq;
pub(crate) use msgp_reader::MsgpReader;
pub use msgp_type::MsgpType;
pub use values::Values;
pub use s3lite_types::reloc::misc::EMPTY_DISK_ID;


use s3lite_types::cmd::{
    CheckPartsResp, DeleteBulkReq, DeleteVersionsErrsResp,
    FileInfo, FileInfoVersions, RawFileInfo, ReadPartsReq, ReadPartsResp, StatInfo,
};
use crate::prelude::Result;

msgp_type!(FileInfo, RawFileInfo, FileInfoVersions, DeleteVersionsErrsResp, ReadPartsReq, ReadPartsResp, CheckPartsResp, StatInfo, DeleteBulkReq);
