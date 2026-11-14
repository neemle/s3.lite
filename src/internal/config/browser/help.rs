//! PORT OF go-src/internal/config/browser/help.go (60 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// Help template for browser feature.
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

pub static Help: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: browserCSPPolicy.to_string(),
            Description: "set Content-Security-Policy response header value".to_string() + &defaultHelpPostfix(browserCSPPolicy),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: browserHSTSSeconds.to_string(),
            Description: "set Strict-Transport-Security 'max-age' amount of seconds value".to_string() + &defaultHelpPostfix(browserHSTSSeconds),
            Optional: true,
            Type: "number".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: browserHSTSIncludeSubdomains.to_string(),
            Description: "turn 'on' to set Strict-Transport-Security 'includeSubDomains' directive".to_string() + &defaultHelpPostfix(browserHSTSIncludeSubdomains),
            Optional: true,
            Type: "boolean".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: browserHSTSPreload.to_string(),
            Description: "turn 'on' to set Strict-Transport-Security 'preload' directive".to_string() + &defaultHelpPostfix(browserHSTSPreload),
            Optional: true,
            Type: "boolean".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: browserReferrerPolicy.to_string(),
            Description: "set Referrer-Policy response header value".to_string() + &defaultHelpPostfix(browserReferrerPolicy),
            Optional: true,
            Type: "string".to_string(),
            ..Default::default()
        },
    ])
});
