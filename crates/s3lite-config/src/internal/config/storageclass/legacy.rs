//! PORT OF go-src/internal/config/storageclass/legacy.go (40 lines)
#![warn(unused_must_use)]
use crate::internal::config::storageclass::storage_class::{CLASS_RRS, CLASS_STANDARD, Config};
use base64::Engine as _;
use crate::internal::config;

// SetStorageClass - One time migration code needed, for migrating from older config to new for StorageClass.
pub fn set_storage_class(server_config: &mut config::Config, cfg: &Config) {
    if cfg.standard.string().len() == 0 && cfg.rrs.string().len() == 0 {
        // Do not enable storage-class if no settings found.
        return;
    }
    server_config.entry(config::STORAGE_CLASS_SUB_SYS.to_string()).or_default().insert(
        config::DEFAULT.to_string(),
        config::KVS(vec![
            config::KV {
                key: CLASS_STANDARD.to_string(),
                value: cfg.standard.string(),
                ..Default::default()
            },
            config::KV {
                key: CLASS_RRS.to_string(),
                value: cfg.rrs.string(),
                ..Default::default()
            },
        ]),
    );
}
