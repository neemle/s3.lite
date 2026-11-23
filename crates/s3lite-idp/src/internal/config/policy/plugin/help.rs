//! PORT OF go-src/internal/config/policy/plugin/help.go (56 lines)
#![warn(unused_must_use)]
use crate::internal::config::policy::plugin::config::{AUTH_TOKEN, DEFAULT_KVS, ENABLE_HTTP2, URL};
use crate::internal::config;
use std::sync::LazyLock;

// Help template for Access Management Plugin policy feature.
pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

pub static HELP: LazyLock<config::HelpKVS> = LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: URL.to_string(),
            description: format!("{}{}", r#"plugin hook endpoint (HTTP(S)) e.g. "http://localhost:8181/v1/data/httpapi/authz/allow""#, default_help_postfix(URL)),
            type_: "url".to_string(),
            sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            key: AUTH_TOKEN.to_string(),
            description: format!("{}{}", "authorization header for plugin hook endpoint", default_help_postfix(AUTH_TOKEN)),
            optional: true,
            type_: "string".to_string(),
            sensitive: true,
            secret: true,
            ..Default::default()
        },
        config::HelpKV {
            key: ENABLE_HTTP2.to_string(),
            description: format!("{}{}", "Enable experimental HTTP2 support to connect to plugin service", default_help_postfix(ENABLE_HTTP2)),
            optional: true,
            type_: "bool".to_string(),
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
