use crate::internal::bucket::object::lock::lock::ntp_clock::*;
use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::sync::LazyLock;
use crate::internal::{amztime, logger};
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use chrono::Utc;
use crate::internal::bucket::object::lock::lock::ntp_clock::utc_now_ntp;
use crate::internal::bucket::object::lock::lock::ret_mode::RetMode;
use crate::internal::bucket::object::lock::lock::legal_hold_status::LegalHoldStatus;

pub(crate) const LOG_SUBSYS: &str = "locking";

/// Enabled indicates object locking is enabled
pub const ENABLED: &str = "Enabled";

/// RetGovernance - governance mode.
pub static RET_GOVERNANCE: LazyLock<RetMode> = LazyLock::new(|| RetMode("GOVERNANCE".to_string()));

/// RetCompliance - compliance mode.
pub static RET_COMPLIANCE: LazyLock<RetMode> = LazyLock::new(|| RetMode("COMPLIANCE".to_string()));

/// LegalHoldOn - legal hold is on.
pub static LEGAL_HOLD_ON: LazyLock<LegalHoldStatus> = LazyLock::new(|| LegalHoldStatus("ON".to_string()));

/// LegalHoldOff - legal hold is off.
pub static LEGAL_HOLD_OFF: LazyLock<LegalHoldStatus> = LazyLock::new(|| LegalHoldStatus("OFF".to_string()));

// Bypass retention governance header.
pub const AMZ_OBJECT_LOCK_BYPASS_RET_GOVERNANCE: &str = "X-Amz-Bypass-Governance-Retention";

pub const AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE: &str = "X-Amz-Object-Lock-Retain-Until-Date";

pub const AMZ_OBJECT_LOCK_MODE: &str = "X-Amz-Object-Lock-Mode";

pub const AMZ_OBJECT_LOCK_LEGAL_HOLD: &str = "X-Amz-Object-Lock-Legal-Hold";

// Maximum support retention days and years supported by AWS S3.
// This is tested through the object lock API
pub(crate) const MAXIMUM_RETENTION_DAYS: u64 = 36500;

pub(crate) const MAXIMUM_RETENTION_YEARS: u64 = 100;

// Maximum 4KiB size per object lock config.
pub(crate) const MAX_OBJECT_LOCK_CONFIG_SIZE: u64 = 1 << 12;

// Maximum 4KiB size per object retention config.
pub(crate) const MAX_OBJECT_RETENTION_SIZE: u64 = 1 << 12;
