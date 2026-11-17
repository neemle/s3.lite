//! PORT OF go-src/internal/config/policy/plugin/help.go (56 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;

// Help template for Access Management Plugin policy feature.
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

pub static Help: LazyLock<config::HelpKVS> = LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: URL.to_string(),
            Description: format!("{}{}", r#"plugin hook endpoint (HTTP(S)) e.g. "http://localhost:8181/v1/data/httpapi/authz/allow""#, defaultHelpPostfix(URL)),
            Type: "url".to_string(),
            Sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: AuthToken.to_string(),
            Description: format!("{}{}", "authorization header for plugin hook endpoint", defaultHelpPostfix(AuthToken)),
            Optional: true,
            Type: "string".to_string(),
            Sensitive: true,
            Secret: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: EnableHTTP2.to_string(),
            Description: format!("{}{}", "Enable experimental HTTP2 support to connect to plugin service", defaultHelpPostfix(EnableHTTP2)),
            Optional: true,
            Type: "bool".to_string(),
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
