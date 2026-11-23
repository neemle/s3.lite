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

// anonymous Erasure struct of formatErasureV2 / formatErasureV3
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename = "formatErasureV2_Erasure")]
pub struct FormatErasureV2Erasure {
    #[serde(rename = "version", default)]
    pub version: String, // Version of 'xl' format.
    #[serde(rename = "this", default)]
    pub this: String, // This field carries assigned disk uuid.
    // Sets field carries the input disk order generated the first
    // time when fresh disks were supplied, it is a two dimensional
    // array second dimension represents list of disks used per set.
    #[serde(rename = "sets", default)]
    pub sets: Vec<Vec<String>>,
    // Distribution algorithm represents the hashing algorithm
    // to pick the right set index for an object.
    #[serde(rename = "distributionAlgo", default)]
    pub distribution_algo: String,
}
