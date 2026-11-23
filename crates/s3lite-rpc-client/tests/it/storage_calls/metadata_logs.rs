use crate::common::*;
use s3lite_ports::ports::storage::*;
use s3lite_rpc_client::cmd::*;
use s3lite_rpc_proto::cmd::*;
use s3lite_types::cmd::*;
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid;
use s3lite_grid::internal::grid::{RemoteErr, TestGrid, setup_test_grid};
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::reloc::xl_consts::ReadOptions;
use s3lite_types::reloc::usage_cache::{DataUsageCache, DataUsageCacheInfo, DataUsageEntry};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use crate::storage_calls::call_log::CallLog;

// What the far drive saw of each metadata call.
pub(super) struct MetadataLogs {
    pub(super) write: CallLog<(String, String, String, String)>,
    pub(super) update: CallLog<(String, String)>,
    pub(super) delete: CallLog<(String, String, bool)>,
    pub(super) rename: CallLog<(String, String, String, String)>,
    pub(super) part: CallLog<(String, String, Vec<u8>, String)>,
    pub(super) write_all: CallLog<(String, String, Vec<u8>)>,
    pub(super) delete_file: CallLog<(String, String, bool)>,
}
