//! Items lowered out of `cmd/object_api_utils/part_02_clean_metadata_keys` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::cmd::ObjectInfo;
use crate::cmd::Result;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_kernel::domain::kernel::objnames::SYS_RESERVED_BUCKET;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_config::internal::config::compress;
use s3lite_etcd::internal::config::dns;
use s3lite_crypto::internal::crypto;
use crate::internal::http as xhttp;
use s3lite_kernel::domain::kernel::bucketname;
use s3lite_kernel::domain::kernel::wildcard;
use s3lite_sio;
use s3lite_kernel::domain::kernel::net;
pub use s3lite_types::reloc::misc::{clean_metadata_keys, extract_e_tag};

// HasPrefix - Prefix matcher, a case sensitive match.
pub fn has_prefix(text: &str, prefix: &str) -> bool {
    text.starts_with(prefix)
}

// Validates if two strings are equal.
pub fn is_string_equal(s1: &str, s2: &str) -> bool {
    s1 == s2
}

// Ignores all reserved bucket names or invalid bucket names.
pub fn is_reserved_or_invalid_bucket(bucket_entry: &str, strict: bool, sys_dirs: &SysDirs) -> bool {
    if bucket_entry.is_empty() {
        return true;
    }

    let bucket_entry = bucket_entry.strip_suffix(SLASH_SEPARATOR).unwrap_or(bucket_entry);
    if strict {
        if bucketname::validate_strict(bucket_entry).is_err() {
            return true;
        }
    } else if bucketname::validate(bucket_entry).is_err() {
        return true;
    }
    // Both are asked (no short circuit): the meta bucket starts with a dot, no valid bucket name, so the checks above
    // have refused it already and only the reserved bucket is left to tell.
    is_sys_meta_bucket(sys_dirs, bucket_entry) | is_sys_reserved_bucket(bucket_entry)
}

// Returns true if input bucket is the system directory of this deployment (the reserved meta bucket).
pub fn is_sys_meta_bucket(sys_dirs: &SysDirs, bucket_name: &str) -> bool {
    bucket_name == sys_dirs.meta()
}

// Returns true if input bucket is a reserved s3.lite bucket 's3.lite'.
pub fn is_sys_reserved_bucket(bucket_name: &str) -> bool {
    bucket_name == SYS_RESERVED_BUCKET
}

pub fn part_number_to_range_spec(oi: &ObjectInfo, part_number: i32) -> Result<Option<HTTPRangeSpec>> {
    if oi.size == 0 || oi.parts.is_empty() {
        return Ok(None);
    }

    // For an encrypted, uncompressed object derive each part's plaintext length
    // from the stored ciphertext length instead of trusting ActualSize: parts
    // written before this was normalised record the ciphertext length there.
    // The range returned here is consumed in the plaintext domain, where
    // GetDecryptedRange and DecryptedSize both use exactly this arithmetic.
    let (_, is_encrypted) = crypto::is_encrypted(&oi.user_defined);
    let derive_from_size = is_encrypted && !oi.is_compressed();

    let mut start: i64 = 0;
    let mut end: i64 = -1;
    let mut i = 0usize;
    while i < oi.parts.len() && (i as i32) < part_number {
        let mut part_size = oi.parts[i].actual_size;
        if derive_from_size {
            let Ok(decrypted) = sio::decrypted_size(oi.parts[i].size as u64) else {
                return Err(anyhow::Error::new(TamperError::ObjectTampered));
            };
            part_size = decrypted as i64;
        }
        start = end + 1;
        end = start + part_size - 1;
        i += 1;
    }

    Ok(Some(HTTPRangeSpec { start: start, end: end, ..Default::default() }))
}
