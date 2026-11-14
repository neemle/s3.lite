//! PORT OF go-src/internal/config/etcd/help.go (68 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// etcd config documented in default config
pub fn defaultHelpPostfix(key: &str) -> String {
    config::DefaultHelpPostfix(&DefaultKVS, key)
}

pub static Help: once_cell::sync::Lazy<config::HelpKVS> = once_cell::sync::Lazy::new(|| {
    config::HelpKVS(vec![
        config::HelpKV {
            Key: Endpoints.to_string(),
            Description: "comma separated list of etcd endpoints".to_string() + &defaultHelpPostfix(Endpoints),
            Type: "csv".to_string(),
            Sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: PathPrefix.to_string(),
            Description: "namespace prefix to isolate tenants".to_string() + &defaultHelpPostfix(PathPrefix),
            Optional: true,
            Type: "path".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: CoreDNSPath.to_string(),
            Description: "shared bucket DNS records".to_string() + &defaultHelpPostfix(CoreDNSPath),
            Optional: true,
            Type: "path".to_string(),
            ..Default::default()
        },
        config::HelpKV {
            Key: ClientCert.to_string(),
            Description: "client cert for mTLS authentication".to_string() + &defaultHelpPostfix(ClientCert),
            Optional: true,
            Type: "path".to_string(),
            Sensitive: true,
            ..Default::default()
        },
        config::HelpKV {
            Key: ClientCertKey.to_string(),
            Description: "client cert key for mTLS authentication".to_string() + &defaultHelpPostfix(ClientCertKey),
            Optional: true,
            Type: "path".to_string(),
            Sensitive: true,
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
