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
use crate::cmd::format_erasure::format_erasure_v3_erasure::FormatErasureV3Erasure;

// formatErasureV3 struct is same as formatErasureV2 struct except that formatErasureV3.Erasure.Version is "3" indicating
// the simplified multipart backend which is a flat hierarchy now.
// In .minio.sys/multipart we have:
// sha256(bucket/object)/uploadID/[xl.meta, part.1, part.2 ....]
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename = "formatErasureV3")]
pub struct FormatErasureV3 {
    #[serde(flatten)]
    pub format_meta_v1: FormatMetaV1,
    #[serde(rename = "xl", default)]
    pub erasure: FormatErasureV3Erasure,
    #[serde(skip)]
    pub info: DiskInfo,
}

impl FormatErasureV3 {
pub fn drives(&self) -> usize {
        self.erasure.sets.iter().map(Vec::len).sum()
    }

/// A copy of the format without the drive info (which is not part of `format.json`).
    pub fn duplicate(&self) -> FormatErasureV3 {
        FormatErasureV3 { info: DiskInfo::default(), ..self.clone() }
    }
}
