//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

/// Version id of an object written without versioning ("null version").
pub const nullVersionID: &str = "null";

/// XL metadata file carries per object metadata.
pub const xlStorageFormatFile: &str = "xl.meta";

/// ReadOptions optional inputs for ReadVersion.
#[derive(Clone, Debug, Default)]
pub struct ReadOptions {
    pub InclFreeVersions: bool,
    pub ReadData: bool,
    pub Healing: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_version_id_is_the_literal_null() {
        assert_eq!(nullVersionID, "null");
    }

    #[test]
    fn read_options_default_asks_for_nothing_extra() {
        let o = ReadOptions::default();
        assert!(!o.InclFreeVersions && !o.ReadData && !o.Healing);
    }
}
