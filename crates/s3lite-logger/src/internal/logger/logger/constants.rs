use crate::internal::logger::stack_trace::StackTrace;
use crate::internal::logger::utils::{AsLogErr, fmt_sprintf, is_ignored_error};
use s3lite_ctx::Ctx;
use crate::prelude::Error;
use std::sync::{Arc, LazyLock};
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use highway::HighwayHash;
use crate::admin_types;
use crate::admin_types::logger::log;
use crate::internal::color;
use s3lite_time::Timestamp;
use crate::internal::logger::console::fatal;
use crate::internal::logger::hooks::deployment_id;
use crate::internal::logger::reqinfo::{ReqInfo, request_info};
use crate::internal::logger::targets::{CONSOLE_TGT, system_targets};
use anyhow::anyhow;
use std::collections::HashMap;
use crate::internal::logger::logger::log_entry::default_error_format;
use crate::internal::logger::logger::err_critical_t::ErrCriticalT;

// HighwayHash key for logging in anonymous mode
pub const MAGIC_HIGHWAY_HASH256_KEY: [u8; 32] = [
    0x4b, 0xe7, 0x34, 0xfa, 0x8e, 0x23, 0x8a, 0xcd, 0x26, 0x3e, 0x83, 0xe6, 0xbb, 0x96, 0x85, 0x52, 0x04, 0x0f, 0x93, 0x5d, 0xa3, 0x9f,
    0x44, 0x14, 0x97, 0xe0, 0x9d, 0x13, 0x22, 0xde, 0x36, 0xa0,
];

// Enumerated level types
// Log types errors
pub const FATAL_KIND: &str = admin_types::LOG_KIND_FATAL;

pub const WARNING_KIND: &str = admin_types::LOG_KIND_WARNING;

pub const ERROR_KIND: &str = admin_types::LOG_KIND_ERROR;

pub const EVENT_KIND: &str = admin_types::LOG_KIND_EVENT;

pub const INFO_KIND: &str = admin_types::LOG_KIND_INFO;

// DisableLog avoids printing error/event/info kind of logs
pub static DISABLE_LOG: AtomicBool = AtomicBool::new(false);

// Output allows configuring custom writer, defaults to os.Stderr
pub static OUTPUT: LazyLock<parking_lot::Mutex<Box<dyn Write + Send>>> = LazyLock::new(|| parking_lot::Mutex::new(Box::new(std::io::stderr())));

// TimeFormat - logging time format.
// (Go layout "15:04:05 MST 01/02/2006", expressed as a chrono format string)
pub const TIME_FORMAT: &str = "%H:%M:%S %Z %m/%d/%Y";

// quietFlag: Hide startup messages if enabled
// jsonFlag: Display in JSON format, if enabled
pub static QUIET_FLAG: AtomicBool = AtomicBool::new(false);

pub static JSON_FLAG: AtomicBool = AtomicBool::new(false);

pub static ANON_FLAG: AtomicBool = AtomicBool::new(false);

// Custom function to format error
// can be registered by RegisterError
pub(crate) static ERROR_FMT_FUNC: LazyLock<parking_lot::RwLock<Arc<dyn Fn(&str, &Error, bool) -> String + Send + Sync>>> = LazyLock::new(|| {
    parking_lot::RwLock::new(Arc::new(default_error_format))
});

pub const ERR_CRITICAL: ErrCriticalT = ErrCriticalT;
