//! PORT OF go-src/internal/config/drive/help.go (35 lines)
#![warn(unused_must_use)]
use crate::internal::config;

// MaxTimeout is the max timeout for drive
pub(crate) static MAX_TIMEOUT: &str = "max_timeout";

// HelpDrive is help for drive
pub static HELP_DRIVE: std::sync::LazyLock<config::HelpKVS> = std::sync::LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: MAX_TIMEOUT.to_string(),
            type_: "string".to_string(),
            description: "set per call max_timeout for the drive, defaults to 30 seconds".to_string(),
            optional: true,
            ..Default::default()
        },
    ])
});
