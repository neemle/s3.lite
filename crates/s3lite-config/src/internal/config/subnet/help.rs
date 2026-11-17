//! PORT OF go-src/internal/config/subnet/help.go (51 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;
use std::sync::LazyLock;

pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

// HelpSubnet - provides help for subnet api key config
pub static HelpSubnet: LazyLock<config::HelpKVS> = LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: config::License.to_string(),
            Type: "string".to_string(),
            Description: format!("{}{}", "Enterprise license for the cluster", defaultHelpPostfix(config::License)),
            Optional: true,
            Sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: config::APIKey.to_string(),
            Type: "string".to_string(),
            Description: format!("{}{}", "Enterprise license API key for the cluster", defaultHelpPostfix(config::APIKey)),
            Optional: true,
            Sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: config::Proxy.to_string(),
            Type: "string".to_string(),
            Description: format!("{}{}", "HTTP(s) proxy URL to use for connecting to SUBNET", defaultHelpPostfix(config::Proxy)),
            Optional: true,
            Sensitive: true,
            ..Default::default()
        },
    ])
});
