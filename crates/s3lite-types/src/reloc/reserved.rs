//! Relocation step: see `reloc/mod.rs`.
#![warn(unused_must_use)]

// Reserved bucket name and path live in the kernel (shared with s3lite-rpc-proto); re-exported so the type stems find
// every reserved name in one place.
pub use s3lite_kernel::domain::kernel::objnames::{SYS_RESERVED_BUCKET, SYS_RESERVED_BUCKET_PATH};

// The prefix of internal metadata keys is a deployment setting (`S3LITE_INTERNAL_META_PREFIX`, see
// `s3lite_kernel::domain::kernel::metaprefix`). The process uses one logical prefix, the constants below; the configured
// one only appears in `xl.meta` and in inter-node storage calls, and `xlMetaV2Version` translates at that boundary.
pub use s3lite_kernel::domain::kernel::metaprefix::{has_internal_prefix, has_internal_prefix_longer, to_logical, MetaPrefix};

/// ReservedMetadataPrefix is the prefix of a metadata key which is reserved and for internal use only.
pub const RESERVED_METADATA_PREFIX: &str = s3lite_kernel::domain::kernel::metaprefix::LOGICAL_CANONICAL;

/// Lower-case spelling of [`ReservedMetadataPrefix`] (used for case-insensitive header matching).
pub const RESERVED_METADATA_PREFIX_LOWER: &str = s3lite_kernel::domain::kernel::metaprefix::LOGICAL_LOWER;

/// `x-amz-tagging-directive` value that keeps the tags of the source object ("ACCESS": proxy / replicate with access).
pub const ACCESS_DIRECTIVE: &str = "ACCESS";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_prefixes_are_case_variants_of_each_other() {
        assert_eq!(RESERVED_METADATA_PREFIX.to_lowercase(), RESERVED_METADATA_PREFIX_LOWER);
        assert!(RESERVED_METADATA_PREFIX.ends_with('-') && RESERVED_METADATA_PREFIX_LOWER.starts_with("x-s3lite-internal-"));
        assert!(has_internal_prefix(RESERVED_METADATA_PREFIX) && has_internal_prefix(RESERVED_METADATA_PREFIX_LOWER));
    }

    #[test]
    fn reserved_bucket_path_is_slash_plus_bucket() {
        assert_eq!(SYS_RESERVED_BUCKET_PATH, format!("/{}", SYS_RESERVED_BUCKET));
        assert_eq!(ACCESS_DIRECTIVE, "ACCESS");
    }
}
