//! PORT OF go-src/internal/config/scanner/help.go (48 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;

pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

// Help provides help for config values
pub static Help: LazyLock<config::HelpKVS> = LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: Speed.to_string(),
            Description: format!("{}{}", "customize scanner speed (default|slowest|slow|fast|fastest)", defaultHelpPostfix(Speed)),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ExcessVersions.to_string(),
            Description: format!("{}{}", "alert per object beyond this many versions", defaultHelpPostfix(ExcessVersions)),
            Optional: true,
            Type: "int".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ExcessFolders.to_string(),
            Description: format!("{}{}", "alert beyond this many sub-folders per folder in an erasure set", defaultHelpPostfix(ExcessFolders)),
            Optional: true,
            Type: "int".to_string(),
            ..Default::default()
        },
    ])
});
