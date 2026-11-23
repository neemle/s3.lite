use crate::internal::ioutil as xioutil;
use crate::env::{EngineHost, StorageOpts};
use crate::support::{boot_log_if, is_err};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ports::cmd::healing_tracker::init_healing_tracker;
use s3lite_ports::ports::storage::{RenameMove, StorageAPI, StoragePath};
use s3lite_types::cmd::{DeleteOptions, DiskInfo, DiskInfoOptions};
use s3lite_types::cmd::storage_errors::{StorageError, os_err_to_file_err};
use s3lite_types::domain::types::format_meta::{FORMAT_CONFIG_FILE, FORMAT_META_VERSION_V1, FormatMetaV1};
use s3lite_types::reloc::misc::must_get_uuid;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::gojson;
use crate::cmd::erasure_metadata_utils::reduce_write_quorum_errs;
use s3lite_types::cmd::endpoint::Endpoints;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::domain::types::typed_errors::RequestError;
use std::collections::HashMap;
use crate::domain::kernel::units;
use crate::internal::{color, config, logger};
use crate::internal::config::storageclass;

// encoding/json








// Represents Erasure backend.
pub(crate) const FORMAT_BACKEND_ERASURE: &str = "xl";

// Represents Erasure backend - single drive
pub(crate) const FORMAT_BACKEND_ERASURE_SINGLE: &str = "xl-single";

// formatErasureV1.Erasure.Version - version '1'.
pub(crate) const FORMAT_ERASURE_VERSION_V1: &str = "1";

// formatErasureV2.Erasure.Version - version '2'.
pub(crate) const FORMAT_ERASURE_VERSION_V2: &str = "2";

// formatErasureV3.Erasure.Version - version '3'.
pub(crate) const FORMAT_ERASURE_VERSION_V3: &str = "3";

// Distribution algorithm used, legacy
pub const FORMAT_ERASURE_VERSION_V2_DISTRIBUTION_ALGO_V1: &str = "CRCMOD";

// Distributed algorithm used, with N/2 default parity
pub const FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V2: &str = "SIPMOD";

// Distributed algorithm used, with EC:4 default parity
pub const FORMAT_ERASURE_VERSION_V3_DISTRIBUTION_ALGO_V3: &str = "SIPMOD+PARITY";

// Offline disk UUID represents an offline disk.
pub const OFFLINE_DISK_UUID: &str = "ffffffff-ffff-ffff-ffff-ffffffffffff";
