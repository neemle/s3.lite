use s3lite_time::Timestamp;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_types::cmd::{CHECK_PART_SUCCESS, CheckPartsResp, FileInfo};
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use chrono::{DateTime, Utc};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::{BitrotStreamSpec, bitrot_verify, conv_part_err_to_int};
use anyhow::anyhow;
use s3lite_ctx::Ctx;
use crate::admin_types;

// The object `bucket`/`object` whose copies on the drives are audited, the newest metadata of it (`latest_meta`) and how
// the copies are compared and scanned.
#[derive(Clone, Copy)]
pub struct PartsAudit<'a> {
    pub latest_meta: &'a FileInfo,
    pub filter_by_e_tag: bool,
    pub bucket: &'a str,
    pub object: &'a str,
    pub scan_mode: admin_types::HealScanMode,
}
