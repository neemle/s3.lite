//! PORT OF go-src/internal/config/batch/help.go (49 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// Help template for batch feature.
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

// Help provides help for config values
pub static Help: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: ReplicationWorkersWait.to_string(),
            Description: "maximum sleep duration between objects to slow down batch replication operation".to_string() + &defaultHelpPostfix(ReplicationWorkersWait),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: KeyRotationWorkersWait.to_string(),
            Description: "maximum sleep duration between objects to slow down batch keyrotation operation".to_string() + &defaultHelpPostfix(KeyRotationWorkersWait),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ExpirationWorkersWait.to_string(),
            Description: "maximum sleep duration between objects to slow down batch expiration operation".to_string() + &defaultHelpPostfix(ExpirationWorkersWait),
            Optional: true,
            Type: "duration".to_string(),
            ..Default::default()
        },
    ])
});
