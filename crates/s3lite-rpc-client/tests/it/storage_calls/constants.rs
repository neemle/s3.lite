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

pub(super) const DISK: &str = "/data/disk1";

// ---- the calls that go over REST ----

pub(super) const REST_DISK: &str = "/data/rest-disk";
