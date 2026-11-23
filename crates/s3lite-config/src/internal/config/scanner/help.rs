//! PORT OF go-src/internal/config/scanner/help.go (48 lines)
#![warn(unused_must_use)]
use crate::internal::config::scanner::scanner::{DEFAULT_KVS, EXCESS_FOLDERS, EXCESS_VERSIONS, SPEED};
use base64::Engine as _;
use crate::internal::config;
use std::sync::LazyLock;

pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

// Help provides help for config values
pub static HELP: LazyLock<config::HelpKVS> = LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: SPEED.to_string(),
            description: format!("{}{}", "customize scanner speed (default|slowest|slow|fast|fastest)", default_help_postfix(SPEED)),
            optional: true,
            type_: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: EXCESS_VERSIONS.to_string(),
            description: format!("{}{}", "alert per object beyond this many versions", default_help_postfix(EXCESS_VERSIONS)),
            optional: true,
            type_: "int".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: EXCESS_FOLDERS.to_string(),
            description: format!("{}{}", "alert beyond this many sub-folders per folder in an erasure set", default_help_postfix(EXCESS_FOLDERS)),
            optional: true,
            type_: "int".to_string(),
            ..Default::default()
        },
    ])
});
