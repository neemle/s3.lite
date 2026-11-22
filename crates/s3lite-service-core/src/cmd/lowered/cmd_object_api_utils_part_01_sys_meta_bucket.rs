//! Items lowered out of `cmd/object_api_utils/part_01_sys_meta_bucket` so that the crates form a DAG (services split, phase A).

use crate::cmd::Result;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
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
pub use s3lite_kernel::domain::kernel::pathjoin::{has_suffix_byte, path_join};
pub use s3lite_types::reloc::misc::{clean_metadata, remove_standard_storage_class, ROLLBACK_ID_KEY};
pub use s3lite_types::reloc::misc::{must_get_uuid, must_get_uuid_bytes};

// DNS separator (period), used for bucket name validation.
pub const DNS_DELIMITER: &str = ".";

// On compressed files bigger than this;
pub const COMP_READ_AHEAD_SIZE: i64 = 100 << 20;

// Read this many buffers ahead.
pub const COMP_READ_AHEAD_BUFFERS: usize = 5;

// Size of each buffer.
pub const COMP_READ_AHEAD_BUF_SIZE: usize = 1 << 20;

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
