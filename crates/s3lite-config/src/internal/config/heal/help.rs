//! PORT OF go-src/internal/config/heal/help.go (55 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// Help template for caching feature.
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

// Help provides help for config values
pub static Help: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: Bitrot.to_string(),
            Description: "perform bitrot scan on drives when checking objects during scanner".to_string() + &defaultHelpPostfix(Bitrot),
            Optional: true,
            Type: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: Sleep.to_string(),
            Description: "maximum sleep duration between objects to slow down heal operation".to_string() + &defaultHelpPostfix(Sleep),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: IOCount.to_string(),
            Description: "maximum IO requests allowed between objects to slow down heal operation".to_string() + &defaultHelpPostfix(IOCount),
            Optional: true,
            Type: "int".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: DriveWorkers.to_string(),
            Description: "the number of workers per drive to heal a new disk replacement".to_string() + &defaultHelpPostfix(DriveWorkers),
            Optional: true,
            Type: "int".to_string(),
            ..Default::default()
        },
    ])
});
