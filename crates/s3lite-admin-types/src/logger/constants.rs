use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use crate::logger::LogMask;

// madmin-go api-log.go: LogMaskSrv = 1 << iota, then one bit per level, LogMaskAll = (1 << iota) - 1 (iota = 7
// there).
pub const LOG_MASK_SRV: LogMask = LogMask(1 << 0);

// Deprecated Jan 2024
pub const LOG_MASK_APPLICATION: LogMask = LogMask(1 << 1);

// Deprecated Jan 2024
pub const LOG_MASK_FATAL: LogMask = LogMask(1 << 2);

pub const LOG_MASK_WARNING: LogMask = LogMask(1 << 3);

pub const LOG_MASK_ERROR: LogMask = LogMask(1 << 4);

pub const LOG_MASK_EVENT: LogMask = LogMask(1 << 5);

pub const LOG_MASK_INFO: LogMask = LogMask(1 << 6);

pub const LOG_MASK_ALL: LogMask = LogMask((1 << 7) - 1);

/// The kind of the server's own log entries: the vendor name in upper case.
pub static LOG_KIND_SRV: Ident = Ident::upper("");

pub const LOG_KIND_APPLICATION: &str = "APPLICATION";

pub const LOG_KIND_ALL: &str = "ALL";

// Log levels (kinds of individual log entries).
pub const LOG_KIND_FATAL: &str = "FATAL";

pub const LOG_KIND_WARNING: &str = "WARNING";

pub const LOG_KIND_ERROR: &str = "ERROR";

pub const LOG_KIND_EVENT: &str = "EVENT";

pub const LOG_KIND_INFO: &str = "INFO";
