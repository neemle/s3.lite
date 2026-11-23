//! PORT OF go-src/internal/config/etcd/help.go (68 lines)
#![warn(unused_must_use)]
use crate::internal::config::etcd::etcd::{
    CLIENT_CERT, CLIENT_CERT_KEY, CORE_DNS_PATH, DEFAULT_KVS, ENDPOINTS, PATH_PREFIX,
};
use base64::Engine as _;
use crate::internal::config;

// etcd config documented in default config
pub fn default_help_postfix(key: &str) -> String {
    config::default_help_postfix(&DEFAULT_KVS, key)
}

pub static HELP: std::sync::LazyLock<config::HelpKVS> = std::sync::LazyLock::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            key: ENDPOINTS.to_string(),
            description: "comma separated list of etcd endpoints".to_string() + &default_help_postfix(ENDPOINTS),
            type_: "csv".to_string(),
            sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            key: PATH_PREFIX.to_string(),
            description: "namespace prefix to isolate tenants".to_string() + &default_help_postfix(PATH_PREFIX),
            optional: true,
            type_: "path".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CORE_DNS_PATH.to_string(),
            description: "shared bucket DNS records".to_string() + &default_help_postfix(CORE_DNS_PATH),
            optional: true,
            type_: "path".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            key: CLIENT_CERT.to_string(),
            description: "client cert for mTLS authentication".to_string() + &default_help_postfix(CLIENT_CERT),
            optional: true,
            type_: "path".to_string(),
            sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            key: CLIENT_CERT_KEY.to_string(),
            description: "client cert key for mTLS authentication".to_string() + &default_help_postfix(CLIENT_CERT_KEY),
            optional: true,
            type_: "path".to_string(),
            sensitive: true,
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
