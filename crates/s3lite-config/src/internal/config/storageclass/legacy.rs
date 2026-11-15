//! PORT OF go-src/internal/config/storageclass/legacy.go (40 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::config;

// SetStorageClass - One time migration code needed, for migrating from older config to new for StorageClass.
pub fn SetStorageClass(s: &mut config::Config, cfg: &Config) {
    if cfg.Standard.String().len() == 0 && cfg.RRS.String().len() == 0 {
        // Do not enable storage-class if no settings found.
        return;
    }
    s.entry(config::StorageClassSubSys.to_string()).or_default().insert(
        config::Default.to_string(),
        config::KVS(vec![
            config::KV {
                Key: ClassStandard.to_string(),
                Value: cfg.Standard.String(),
                ..Default::default()
            },
            config::KV {
                Key: ClassRRS.to_string(),
                Value: cfg.RRS.String(),
                ..Default::default()
            },
        ]),
    );
}
