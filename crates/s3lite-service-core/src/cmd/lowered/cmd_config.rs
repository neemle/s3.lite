//! Items lowered out of `cmd/config` so that the crates form a DAG (services split, phase A).

use crate::internal::config;
// moved down into s3lite-types `reloc::misc` (the local drive creates the config volume)
pub use s3lite_types::reloc::misc::SYS_CONFIG_PREFIX;

// s3.lite configuration file.
pub const SYS_CONFIG_FILE: &str = "config.json";
