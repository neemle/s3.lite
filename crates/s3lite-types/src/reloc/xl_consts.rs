//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]

/// Version id of an object written without versioning ("null version").
pub const NULL_VERSION_ID: &str = "null";

/// XL metadata file carries per object metadata.
pub const XL_STORAGE_FORMAT_FILE: &str = "xl.meta";

/// ReadOptions optional inputs for ReadVersion.
#[derive(Clone, Debug, Default)]
pub struct ReadOptions {
    pub incl_free_versions: bool,
    pub read_data: bool,
    pub healing: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_version_id_is_the_literal_null() {
        assert_eq!(NULL_VERSION_ID, "null");
    }

    #[test]
    fn read_options_default_asks_for_nothing_extra() {
        let read_options = ReadOptions::default();
        assert!(!read_options.incl_free_versions && !read_options.read_data && !read_options.healing);
    }
}
