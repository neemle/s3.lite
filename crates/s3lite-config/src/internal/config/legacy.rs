//! PORT OF go-src/internal/config/legacy.go (33 lines)
#![warn(unused_must_use)]
use crate::internal::config::config;
use crate::internal::config::config::{Config, DEFAULT, KV, KVS, REGION_NAME, REGION_SUB_SYS};
use base64::Engine as _;
use rustls::pki_types::pem::PemObject as _;

// One time migration code section

/// SetRegion - One time migration code needed, for migrating from older config to new for server Region.
pub fn set_region(config: &mut Config, name: &str) {
    if name == "" {
        return;
    }
    config.entry(REGION_SUB_SYS.to_string())
        .or_default()
        .insert(
            DEFAULT.to_string(),
            KVS(vec![KV {
                key: REGION_NAME.to_string(),
                value: name.to_string(),
                ..std::default::Default::default()
            }]),
        );
}
