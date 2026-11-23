//! PORT OF go-src/internal/config/heal/help.go (55 lines)
#![warn(unused_must_use)]
use crate::internal::config::heal::heal::{BITROT, DEFAULT_KVS, DRIVE_WORKERS, IO_COUNT, SLEEP};
use base64::Engine as _;
use crate::internal::config;

// Help template for caching feature.
pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

// Help provides help for config values
pub static HELP: std::sync::LazyLock<config::HelpKVS> = std::sync::LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: BITROT.to_string(),
            description: "perform bitrot scan on drives when checking objects during scanner".to_string() + &default_help_postfix(BITROT),
            optional: true,
            type_: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: SLEEP.to_string(),
            description: "maximum sleep duration between objects to slow down heal operation".to_string() + &default_help_postfix(SLEEP),
            optional: true,
            type_: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: IO_COUNT.to_string(),
            description: "maximum IO requests allowed between objects to slow down heal operation".to_string() + &default_help_postfix(IO_COUNT),
            optional: true,
            type_: "int".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: DRIVE_WORKERS.to_string(),
            description: "the number of workers per drive to heal a new disk replacement".to_string() + &default_help_postfix(DRIVE_WORKERS),
            optional: true,
            type_: "int".to_string(),
            ..Default::default()
        },
    ])
});
