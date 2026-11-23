use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use crate::internal::config;
use std::sync::LazyLock;
use crate::pkg::env;
use crate::internal::config::storageclass::storage_class::log_once_fn::LogOnceFn;

// humanize.KiByte
pub(super) const KI_BYTE: u64 = 1024;

// Standard constants for all storage class
// Reduced redundancy storage class
pub const RRS: &str = "REDUCED_REDUNDANCY";

// Standard storage class
pub const STANDARD: &str = "STANDARD";

// Standard constants for config info storage class
pub(crate) const CLASS_STANDARD: &str = "standard";

pub(crate) const CLASS_RRS: &str = "rrs";

pub(crate) const OPTIMIZE: &str = "optimize";

pub(crate) const INLINE_BLOCK: &str = "inline_block";

// Reduced redundancy storage class environment variable
pub(crate) const RRS_ENV: &str = "S3LITE_STORAGE_CLASS_RRS";

// Standard storage class environment variable
pub(crate) const STANDARD_ENV: &str = "S3LITE_STORAGE_CLASS_STANDARD";

// Optimize storage class environment variable
pub(crate) const OPTIMIZE_ENV: &str = "S3LITE_STORAGE_CLASS_OPTIMIZE";

// Inline block indicates the size of the shard
// that is considered for inlining, remember this
// shard value is the value per drive shard it
// will vary based on the parity that is configured
// for the STANDARD storage_class.
// inlining means data and metadata are written
// together in a single file i.e xl.meta
pub(crate) const INLINE_BLOCK_ENV: &str = "S3LITE_STORAGE_CLASS_INLINE_BLOCK";

// Supported storage class scheme is EC
pub(crate) const SCHEME_PREFIX: &str = "EC";

// Default RRS parity is always minimum parity.
pub(crate) const DEFAULT_RRS_PARITY: i32 = 1;

// DefaultKVS - default storage class config
pub static DEFAULT_KVS: LazyLock<config::KVS> = LazyLock::new(|| {
    config::KVS(vec![
        config::KV {
            key: CLASS_STANDARD.to_string(),
            value: String::new(),
            ..Default::default()
        },
        config::KV {
            key: CLASS_RRS.to_string(),
            value: "EC:1".to_string(),
            ..Default::default()
        },
        config::KV {
            key: OPTIMIZE.to_string(),
            value: "availability".to_string(),
            ..Default::default()
        },
        config::KV {
            key: INLINE_BLOCK.to_string(),
            value: String::new(),
            hidden_if_empty: true,
            ..Default::default()
        },
    ])
});

pub(super) static LOG_ONCE_HOOK: std::sync::OnceLock<LogOnceFn> = std::sync::OnceLock::new();
