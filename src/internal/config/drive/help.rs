//! PORT OF go-src/internal/config/drive/help.go (35 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// MaxTimeout is the max timeout for drive
pub static MaxTimeout: &str = "max_timeout";

// HelpDrive is help for drive
pub static HelpDrive: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: MaxTimeout.to_string(),
            Type: "string".to_string(),
            Description: "set per call max_timeout for the drive, defaults to 30 seconds".to_string(),
            Optional: true,
            ..Default::default()
        },
    ])
});
