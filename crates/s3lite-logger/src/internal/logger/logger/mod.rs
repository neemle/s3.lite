//! PORT OF go-src/internal/logger/logger.go (460 lines)

#![warn(unused_must_use)]

mod constants;
mod log_entry;
mod fatal_option;
mod err_critical_t;

pub use constants::{
    ANON_FLAG, DISABLE_LOG, ERROR_KIND, ERR_CRITICAL, EVENT_KIND, FATAL_KIND, INFO_KIND,
    JSON_FLAG, MAGIC_HIGHWAY_HASH256_KEY, OUTPUT, QUIET_FLAG, TIME_FORMAT, WARNING_KIND,
};
pub(crate) use constants::ERROR_FMT_FUNC;
pub use log_entry::{
    critical_if, default_error_format, enable_anonymous, enable_json, enable_quiet, event,
    fatal_if, hash_string, is_json, log_always_if, log_if, log_if_not, register_error,
};
pub(crate) use log_entry::{
    build_log_entry, console_log_if, err_to_entry, log_always_if_option, log_if_error,
    log_if_option, log_to_entry, send_log,
};
pub use err_critical_t::ErrCriticalT;

use fatal_option::{fatal_if_option};
