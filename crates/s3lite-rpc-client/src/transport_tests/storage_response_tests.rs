use std::sync::Arc;
use std::time::Duration;

use s3lite_ctx::Ctx;
use s3lite_http::internal::http::Transport;
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::{FileSlice, FileSource, NSScannerOpts, StoragePath, VersionLoc};
use s3lite_types::cmd::{
    CHECK_PART_FILE_CORRUPT, CHECK_PART_SUCCESS, CheckPartsResp, DeleteBulkReq, DeleteOptions, FileInfo,
    FileInfoVersions, RawFileInfo, StorageError, XlMetaV2, new_endpoint, new_file_info,
};
use s3lite_types::domain::types::typed_errors::RequestError;
use s3lite_types::reloc::erasure::{BitrotVerifier, SHA256, WalkDirOptions};
use s3lite_types::reloc::xl_consts::ReadOptions;

use super::storage_rest_tests::drive_reply;
use super::{DisconnectedGrid, REMOTE};
use crate::cmd::{msgp_decode_bytes, msgp_marshal, new_storage_rest_client};
use super::super::rest_peer::{ScriptedHost, in_memory_http_peer};

#[path = "storage_response_tests/metadata_preserves_tests.rs"]
mod metadata_preserves_tests;
#[path = "storage_response_tests/remote_drive_tests.rs"]
mod remote_drive_tests;
