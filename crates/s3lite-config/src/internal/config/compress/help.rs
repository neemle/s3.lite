//! PORT OF go-src/internal/config/compress/help.go (61 lines)
#![warn(unused_must_use)]
use crate::internal::config::compress::compress::{ALLOW_ENCRYPTED, DEFAULT_KVS, EXTENSIONS, MIME_TYPES};
use base64::Engine as _;
use crate::internal::config;

// Help template for compress feature.
pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

pub static HELP: std::sync::LazyLock<config::HelpKVS> = std::sync::LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: config::ENABLE.to_string(),
            description: "Enable or disable object compression".to_string(),
            type_: "on|off".to_string(),
            optional: true,
            sensitive: false,
            ..Default::default()
        },
        config::HelpKV {
            key: EXTENSIONS.to_string(),
            description: "comma separated file extensions".to_string() + &default_help_postfix(EXTENSIONS),
            optional: true,
            type_: "csv".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: MIME_TYPES.to_string(),
            description: "comma separated wildcard mime-types".to_string() + &default_help_postfix(MIME_TYPES),
            optional: true,
            type_: "csv".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: ALLOW_ENCRYPTED.to_string(),
            description: "enable 'encryption' along with compression".to_string(),
            optional: true,
            type_: "on|off".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: config::COMMENT.to_string(),
            description: config::DEFAULT_COMMENT.to_string(),
            optional: true,
            type_: "sentence".to_string(),
            ..Default::default()
        },
    ])
});
