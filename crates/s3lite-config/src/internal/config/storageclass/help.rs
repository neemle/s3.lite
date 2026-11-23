//! PORT OF go-src/internal/config/storageclass/help.go (54 lines)
#![warn(unused_must_use)]
use crate::internal::config::storageclass::storage_class::{CLASS_RRS, CLASS_STANDARD, DEFAULT_KVS, OPTIMIZE};
use base64::Engine as _;
use crate::internal::config;
use std::sync::LazyLock;

// Help template for storageclass feature.
pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

pub static HELP: LazyLock<config::HelpKVS> = LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: CLASS_STANDARD.to_string(),
            description: format!("{}{}", "set the parity count for default standard storage class", default_help_postfix(CLASS_STANDARD)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CLASS_RRS.to_string(),
            description: format!("{}{}", "set the parity count for reduced redundancy storage class", default_help_postfix(CLASS_RRS)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: OPTIMIZE.to_string(),
            description: format!("{}{}", "optimize parity calculation for standard storage class, set 'capacity' for capacity optimized (no additional parity)", default_help_postfix(OPTIMIZE)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: config::COMMENT.to_string(),
            description: config::DEFAULT_COMMENT.to_string(),
            optional: true,
            type_: "sentence".to_string(),
            ..Default::default()
        },
    ])
});
