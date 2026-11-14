//! PORT OF go-src/internal/config/legacy.go (33 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// One time migration code section

/// SetRegion - One time migration code needed, for migrating from older config to new for server Region.
pub fn SetRegion(c: &mut Config, name: &str) {
    if name == "" {
        return;
    }
    c.entry(RegionSubSys.to_string())
        .or_default()
        .insert(
            Default.to_string(),
            KVS(vec![KV {
                Key: RegionName.to_string(),
                Value: name.to_string(),
                ..std::default::Default::default()
            }]),
        );
}
