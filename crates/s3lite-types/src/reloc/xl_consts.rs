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
