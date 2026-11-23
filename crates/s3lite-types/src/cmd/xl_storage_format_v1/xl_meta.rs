use crate::cmd::xl_storage_format_v1::constants::{XL_META_FORMAT, XL_META_VERSION100, XL_META_VERSION101};

/// Verifies if the backend format metadata is sane by validating
/// the version string and format style.
pub(crate) fn is_xl_meta_format_valid(version: &str, format: &str) -> bool {
    (version == XL_META_VERSION101 ||
        version == XL_META_VERSION100) &&
        format == XL_META_FORMAT
}

/// Verifies if the backend format metadata is sane by validating
/// the ErasureInfo, i.e. data and parity blocks.
pub(crate) fn is_xl_meta_erasure_info_valid(data: usize, parity: usize) -> bool {
    (data >= parity) && (data > 0)
}
