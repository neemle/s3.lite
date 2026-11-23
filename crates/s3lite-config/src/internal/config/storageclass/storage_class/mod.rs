//! PORT OF go-src/internal/config/storageclass/storage-class.go (435 lines)

#![warn(unused_must_use)]

mod constants;
mod storage_class;
mod config;
mod validate_parity;
mod log_once_fn;

pub use constants::{DEFAULT_KVS, RRS, STANDARD};
pub(crate) use constants::{
    CLASS_RRS, CLASS_STANDARD, OPTIMIZE, SCHEME_PREFIX,
};
pub use storage_class::StorageClass;
pub use config::Config;
pub use validate_parity::{
    config_log_once_if, default_parity_blocks, enabled, is_valid, lookup_config,
    parse_storage_class, set_log_once_hook, validate_both_parities, validate_parity,
};
pub(crate) use log_once_fn::LogOnceFn;

