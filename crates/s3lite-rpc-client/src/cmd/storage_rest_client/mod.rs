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
pub(crate) use restore_msgp::{context_with_timeout, msgp_new_reader, wait_for_http_response};
pub use storage_erase::new_storage_rest_client;
pub(crate) use storage_erase::{erase_reader_lifetime, erase_writer_lifetime};
pub(crate) use cancel_func::CancelFunc;
pub use storage_rest_client::StorageRESTClient;
pub use rest_req::RestReq;
pub(crate) use msgp_reader::MsgpReader;
pub use msgp_type::MsgpType;
pub use values::Values;
pub use s3lite_types::reloc::misc::EMPTY_DISK_ID;

use constants::{INVALID_HANDLER};
use restore_msgp::{decode_msgp_body, encode_versions, forward_scanner_resp, read_delete_versions_errs, read_full, same_err_for_all};
use storage_erase::{decode_stat_infos, write_frames};

use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use s3lite_rpc_proto::cmd::{
    AuthTokenError, NsScannerOptions, NsScannerResp, STORAGE_REST_BITROT_ALGO,
    STORAGE_REST_BITROT_HASH, STORAGE_REST_COUNT, STORAGE_REST_DIR_PATH, STORAGE_REST_DISK_ID,
    STORAGE_REST_FILE_PATH, STORAGE_REST_GLOB, STORAGE_REST_HEALING,
    STORAGE_REST_INCL_FREE_VERSIONS, STORAGE_REST_LENGTH, STORAGE_REST_METHOD_APPEND_FILE,
    STORAGE_REST_METHOD_CLEAN_ABANDONED, STORAGE_REST_METHOD_CREATE_FILE,
    STORAGE_REST_METHOD_DELETE_BULK, STORAGE_REST_METHOD_DELETE_VERSIONS,
    STORAGE_REST_METHOD_HEALTH, STORAGE_REST_METHOD_READ_FILE,
    STORAGE_REST_METHOD_READ_FILE_STREAM, STORAGE_REST_METHOD_READ_PARTS,
    STORAGE_REST_METHOD_READ_VERSION, STORAGE_REST_METHOD_READ_XL,
    STORAGE_REST_METHOD_STAT_INFO_FILE, STORAGE_REST_METHOD_VERIFY_FILE, STORAGE_REST_OFFSET,
    STORAGE_REST_ORIG_VOLUME, STORAGE_REST_PREFIX, STORAGE_REST_TOTAL_VERSIONS,
    STORAGE_REST_VERSION, STORAGE_REST_VERSION_ID, STORAGE_REST_VOLUME,
};
use s3lite_types::cmd::{
    CheckPartsHandlerParams, CheckPartsResp, DeleteBulkReq, DeleteFileHandlerParams,
    DeleteOptions, DeleteVersionHandlerParams, DeleteVersionsErrsResp, DiskInfo, DiskInfoOptions,
    FileInfo, FileInfoVersions, ListDirResult, MetadataHandlerParams, ObjectPartInfo, RawFileInfo,
    ReadAllHandlerParams, ReadPartsReq, ReadPartsResp, RenameDataHandlerParams,
    RenameDataInlineHandlerParams, RenameDataResp, RenameFileHandlerParams, RenameOptions,
    RenamePartHandlerParams, StatInfo, UpdateMetadataOpts, VolInfo, WriteAllHandlerParams,
    new_rename_data_inline_handler_params,
};
use std::sync::{Arc, LazyLock};
use crate::internal::{cachevalue, grid, rest};
use crate::env::RpcClientHost;
use s3lite_types::cmd::endpoint::Endpoint;
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::typed_errors::{PeerError, RequestError};
use crate::prelude::Result;
use s3lite_errkit::WireCode;
use std::time::Duration;
use parking_lot::{Mutex, RwLock};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::storage::{
    DeleteVersionOpts, FileSlice, FileSource, NSScannerOpts, RenameMove, StoragePath, VersionLoc,
};
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageEntry};
use std::collections::HashMap;
use chrono::{DateTime, Utc};
use tokio::sync::mpsc;
use s3lite_types::reloc::erasure::{BitrotVerifier, WalkDirOptions};
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_kernel::domain::kernel::pathjoin::path_join;

msgp_type!(FileInfo, RawFileInfo, FileInfoVersions, DeleteVersionsErrsResp, ReadPartsReq, ReadPartsResp, CheckPartsResp, StatInfo, DeleteBulkReq);
