//! PORT OF go-src/internal/config/storageclass/help.go (54 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;

// Help template for storageclass feature.
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

pub static Help: LazyLock<config::HelpKVS> = LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: ClassStandard.to_string(),
            Description: format!("{}{}", "set the parity count for default standard storage class", defaultHelpPostfix(ClassStandard)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ClassRRS.to_string(),
            Description: format!("{}{}", "set the parity count for reduced redundancy storage class", defaultHelpPostfix(ClassRRS)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: Optimize.to_string(),
            Description: format!("{}{}", "optimize parity calculation for standard storage class, set 'capacity' for capacity optimized (no additional parity)", defaultHelpPostfix(Optimize)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: config::Comment.to_string(),
            Description: config::DefaultComment.to_string(),
            Optional: true,
            Type: "sentence".to_string(),
            ..Default::default()
        },
    ])
});
