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

// Beginning of unix time is treated as sentinel value here.
pub static TIME_SENTINEL: LazyLock<Timestamp> = LazyLock::new(Timestamp::epoch);
