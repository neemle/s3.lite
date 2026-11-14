//! PORT OF go-src/internal/config/callhome/help.go (42 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

// HelpCallhome - provides help for callhome config
pub static HelpCallhome: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: Enable.to_string(),
            Type: "on|off".to_string(),
            Description: "legacy callhome setting; retained for compatibility but unsupported by s3.lite".to_string() + &defaultHelpPostfix(Enable),
            Optional: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: Frequency.to_string(),
            Type: "duration".to_string(),
            Description: "time duration between callhome cycles e.g. 24h".to_string() + &defaultHelpPostfix(Frequency),
            Optional: true,
            ..Default::default()
        },
    ])
});
