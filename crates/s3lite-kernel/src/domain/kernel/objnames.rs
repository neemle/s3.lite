//! Object-name and reserved-path constants shared by the storage layout and the inter-node REST routes.
//!
//! They are part of the frozen on-wire / on-disk vocabulary (REST route prefixes are built from them), so the values
//! must never change. They live in the kernel so that the vocabulary crates below the service layer (for example
//! `s3lite-rpc-proto`) can use them without depending on the root crate's handler files.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

/// SlashSeparator - slash separator.
pub const SlashSeparator: &str = "/";

/// SlashSeparatorChar - slash separator as a byte.
pub const SlashSeparatorChar: u8 = b'/';

/// Reserved bucket name (internal routes live below it).
pub const sysReservedBucket: &str = "minio";

/// Reserved bucket path: `SlashSeparator + sysReservedBucket`.
pub const sysReservedBucketPath: &str = "/minio";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserved_path_is_slash_plus_bucket() {
        assert_eq!(sysReservedBucketPath, format!("{}{}", SlashSeparator, sysReservedBucket));
        assert_eq!(SlashSeparatorChar, SlashSeparator.as_bytes()[0]);
    }
}
