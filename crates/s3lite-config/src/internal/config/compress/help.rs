//! PORT OF go-src/internal/config/compress/help.go (61 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// Help template for compress feature.
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

pub static Help: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: config::Enable.to_string(),
            Description: "Enable or disable object compression".to_string(),
            Type: "on|off".to_string(),
            Optional: true,
            Sensitive: false,
            ..Default::default()
        },
        config::HelpKV {
            Key: Extensions.to_string(),
            Description: "comma separated file extensions".to_string() + &defaultHelpPostfix(Extensions),
            Optional: true,
            Type: "csv".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: MimeTypes.to_string(),
            Description: "comma separated wildcard mime-types".to_string() + &defaultHelpPostfix(MimeTypes),
            Optional: true,
            Type: "csv".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: AllowEncrypted.to_string(),
            Description: "enable 'encryption' along with compression".to_string(),
            Optional: true,
            Type: "on|off".to_string(),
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
