//! Relocation step: see `reloc/mod.rs`.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;

// Reserved bucket name and path live in the kernel (shared with s3lite-rpc-proto); re-exported so the type stems find
// every reserved name in one place.
pub use s3lite_kernel::domain::kernel::objnames::{sysReservedBucket, sysReservedBucketPath};

/// ReservedMetadataPrefix is the prefix of a metadata key which is reserved and for internal use only.
pub const ReservedMetadataPrefix: &str = "X-Minio-Internal-";

/// Lower-case spelling of [`ReservedMetadataPrefix`] (used for case-insensitive header matching).
pub const ReservedMetadataPrefixLower: &str = "x-minio-internal-";

/// `x-amz-tagging-directive` value that keeps the tags of the source object ("ACCESS": proxy / replicate with access).
pub const accessDirective: &str = "ACCESS";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_prefixes_are_case_variants_of_each_other() {
        assert_eq!(ReservedMetadataPrefix.to_lowercase(), ReservedMetadataPrefixLower);
        assert!(ReservedMetadataPrefix.ends_with('-') && ReservedMetadataPrefixLower.starts_with("x-minio-internal-"));
    }

    #[test]
    fn reserved_bucket_path_is_slash_plus_bucket() {
        assert_eq!(sysReservedBucketPath, format!("/{}", sysReservedBucket));
        assert_eq!(accessDirective, "ACCESS");
    }
}
