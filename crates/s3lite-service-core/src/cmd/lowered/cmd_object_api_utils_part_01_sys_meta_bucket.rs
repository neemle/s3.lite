//! Items lowered out of `cmd/object_api_utils/part_01_sys_meta_bucket` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::ObjectNamePrefixAsSlash;
use s3lite_types::cmd::ObjectNameTooLong;
use s3lite_types::cmd::CompletePart;
use anyhow::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use crate::cmd::canonicalize_e_tag;
use s3lite_types::domain::types::get_md5_hash;
use crate::cmd::has_prefix;
// Multipart meta prefix (moved down into s3lite-types `reloc::misc`: the local drive creates these volumes).
// The system directory and the volume names derived from it are `SysDirs` (kernel `sysdirs`).
pub use s3lite_types::reloc::misc::MPART_META_PREFIX;
// SlashSeparator / SlashSeparatorChar - slash separator (moved down into the kernel for s3lite-rpc-proto).
pub use s3lite_kernel::domain::kernel::objnames::{SLASH_SEPARATOR, SLASH_SEPARATOR_CHAR};
// Object-name helpers (moved down into the kernel `objnames`, W3 relocation R2).
pub use s3lite_kernel::domain::kernel::objnames::{has_suffix, is_valid_object_name, is_valid_object_prefix};
// retainSlash - retains slash from a path (moved down into the kernel `objnames`).
pub use s3lite_kernel::domain::kernel::objnames::retain_slash;
use s3lite_kernel::domain::kernel::pathjoin::path_join;

// DNS separator (period), used for bucket name validation.
pub(crate) const DNS_DELIMITER: &str = ".";

// On compressed files bigger than this;
pub(crate) const COMP_READ_AHEAD_SIZE: i64 = 100 << 20;

// Read this many buffers ahead.
pub(crate) const COMP_READ_AHEAD_BUFFERS: usize = 5;

// Size of each buffer.
pub(crate) const COMP_READ_AHEAD_BUF_SIZE: usize = 1 << 20;

// getkeyeparator - returns the separator to be used for
// persisting on drive.
pub fn get_key_separator() -> String {
    ":".to_string()
}

// IsValidBucketOrSysName is IsValidBucketName with the special case of the system directory of the deployment.
pub fn is_valid_bucket_or_sys_name(sys_dirs: &SysDirs, bucket: &str) -> bool {
    sys_dirs.is_meta_bucket(bucket) || is_valid_bucket_name(bucket)
}

// IsValidBucketName verifies that a bucket name is in accordance with
// Amazon's requirements (i.e. DNS naming conventions). It must be 3-63
// characters long, and it must be a sequence of one or more labels
// separated by periods. Each label can contain lowercase ascii
// letters, decimal digits and hyphens, but must not begin or end with
// a hyphen. See:
// http://docs.aws.amazon.com/AmazonS3/latest/dev/BucketRestrictions.html
pub fn is_valid_bucket_name(bucket: &str) -> bool {
    if bucket.len() < 3 || bucket.len() > 63 {
        return false;
    }

    // Split on dot and check each piece conforms to rules.
    let mut all_numbers = true;
    let pieces: Vec<&str> = bucket.split(DNS_DELIMITER).collect();
    for piece in pieces.iter() {
        let piece = piece.as_bytes();
        if piece.is_empty() || piece[0] == b'-' || piece[piece.len() - 1] == b'-' {
            // Current piece has 0-length or starts or
            // ends with a hyphen.
            return false;
        }
        // Now only need to check if each piece is a valid
        // 'label' in AWS terminology and if the bucket looks
        // like an IP address.
        let mut is_not_number = false;
        for i in 0..piece.len() {
            if (piece[i] >= b'a' && piece[i] <= b'z') || piece[i] == b'-' {
                // Found a non-digit character, so
                // this piece is not a number.
                is_not_number = true;
            } else if piece[i] >= b'0' && piece[i] <= b'9' {
                // Nothing to do.
            } else {
                // Found invalid character.
                return false;
            }
        }
        all_numbers = all_numbers && !is_not_number;
    }
    // Does the bucket name look like an IP address?
    pieces.len() != 4 || !all_numbers
}

// checkObjectNameForLengthAndSlash -check for the validity of object name length and prefis as slash
pub fn check_object_name_for_length_and_slash(bucket: &str, object: &str) -> Result<()> {
    // Check for the length of object name
    if object.len() > 1024 {
        return Err(ObjectNameTooLong {
            bucket: bucket.to_string(),
            object: object.to_string(), ..Default::default()
        }
        .into());
    }
    // Check for slash as prefix in object name
    if has_prefix(object, SLASH_SEPARATOR) {
        return Err(ObjectNamePrefixAsSlash {
            bucket: bucket.to_string(),
            object: object.to_string(), ..Default::default()
        }
        .into());
    }
    Ok(())
}

// pathsJoinPrefix - like pathJoin retains trailing SlashSeparator
// for all elements, prepends them with 'prefix' respectively.
pub fn paths_join_prefix(prefix: &str, element: &[&str]) -> Vec<String> {
    element.iter().map(|part| path_join(&[prefix, part])).collect()
}

// Create an s3 compatible MD5sum for complete multipart transaction.
pub fn get_complete_multipart_md5(parts: &[CompletePart]) -> String {
    let mut final_md5_bytes: Vec<u8> = Vec::new();
    for part in parts.iter() {
        match hex::decode(canonicalize_e_tag(&part.e_tag)) {
            Err(_) => {
                final_md5_bytes.extend_from_slice(part.e_tag.as_bytes());
            }
            Ok(md5_bytes) => {
                final_md5_bytes.extend_from_slice(&md5_bytes);
            }
        }
    }
    let s3_md5 = format!("{}-{}", get_md5_hash(&final_md5_bytes), parts.len());
    s3_md5
}
