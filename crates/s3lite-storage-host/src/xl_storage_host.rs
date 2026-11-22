//! The host of the local drives (`s3lite_xl_storage::host::XlStorageHost`): reads the drive config, the node name, the
//! mode switches, the trace bus and the OS counters from the state it was built over on every call (the state is set
//! late in the boot sequence and the drive config is reloadable), and calls the data scanner, the directory walker,
//! the `format.json` migration and the start-up cleanup of the engine back. The value is two words (a reference to
//! the state) and `Copy`; the drives keep the host they are opened with and nothing is installed process-wide. The
//! composition code builds it with [`RootXlStorageHost::of`] (`ObjectLayerDeps::from_state`, the storage REST
//! registration, `ScannerService::of`); tests build their own host.
#![warn(unused_must_use)]
use std::sync::Arc;
use s3lite_types::reloc::usage_cache::DataUsageCache;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_xl_storage::cmd::OsMetrics;
use s3lite_service_core::cmd::RootEngineHost;
use s3lite_service_core::cmd::RootXlStorageHost;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::reloc::erasure::WalkDirOptions;
use s3lite_types::cmd::XlMetaSettings;
use s3lite_xl_storage::cmd::XlStorage;
use crate::bg_format_erasure_cleanup_tmp;
use s3lite_erasure::cmd::format_erasure_migrate;
use s3lite_types::cmd::get_byte_buffer;
use crate::xl_storage_ns_scanner;
use s3lite_listing::xl_storage_walk_dir;
use s3lite_ctx::Ctx;
use s3lite_xl_storage::host::{NsScanRequest, TraceBus, WalkDirWriter, XlStorageHost};
use std::sync::atomic::Ordering;
use std::time::Duration;





