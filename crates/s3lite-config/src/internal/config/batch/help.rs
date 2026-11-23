//! PORT OF go-src/internal/config/batch/help.go (49 lines)
#![warn(unused_must_use)]
use crate::internal::config::batch::batch::{
    DEFAULT_KVS, EXPIRATION_WORKERS_WAIT, KEY_ROTATION_WORKERS_WAIT, REPLICATION_WORKERS_WAIT,
};
use base64::Engine as _;
use crate::internal::config;

// Help template for batch feature.
pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

// Help provides help for config values
pub static HELP: std::sync::LazyLock<config::HelpKVS> = std::sync::LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: REPLICATION_WORKERS_WAIT.to_string(),
            description: "maximum sleep duration between objects to slow down batch replication operation".to_string() + &default_help_postfix(REPLICATION_WORKERS_WAIT),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: KEY_ROTATION_WORKERS_WAIT.to_string(),
            description: "maximum sleep duration between objects to slow down batch keyrotation operation".to_string() + &default_help_postfix(KEY_ROTATION_WORKERS_WAIT),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: EXPIRATION_WORKERS_WAIT.to_string(),
            description: "maximum sleep duration between objects to slow down batch expiration operation".to_string() + &default_help_postfix(EXPIRATION_WORKERS_WAIT),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
    ])
});
