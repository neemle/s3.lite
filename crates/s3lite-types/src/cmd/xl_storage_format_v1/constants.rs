
// XL constants.
// XL metadata file carries per object metadata.
pub const XL_STORAGE_FORMAT_FILE_V1: &str = "xl.json";

// constant and shouldn't be changed.
pub const LEGACY_DATA_DIR: &str = "legacy";

// XL metadata constants.
// XL meta version.
pub(crate) const XL_META_VERSION101: &str = "1.0.1";

// XL meta version.
pub(crate) const XL_META_VERSION100: &str = "1.0.0";

// XL meta format string.
pub(crate) const XL_META_FORMAT: &str = "xl";

/// The member of an `xl.json` document that holds the release of the server that wrote it.
pub static XL_V1_SECTION_JSON: s3lite_kernel::domain::kernel::vendor_ident::Ident = s3lite_kernel::domain::kernel::vendor_ident::Ident::name("");
/// The same member in the msgp encoding of a version of this format inside `xl.meta`.
pub static XL_V1_SECTION_MSGP: s3lite_kernel::domain::kernel::vendor_ident::Ident = s3lite_kernel::domain::kernel::vendor_ident::Ident::title("");
