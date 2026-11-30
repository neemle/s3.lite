//! Items lowered out of `cmd/object_api_utils/part_02_clean_metadata_keys` so that the crates form a DAG (services split, phase A).

use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::cmd::ObjectInfo;
use anyhow::Result;
use s3lite_types::reloc::api_errors::TamperError;
use s3lite_crypto::internal::crypto;
use s3lite_sio as sio;

// HasPrefix - Prefix matcher, a case sensitive match.
pub fn has_prefix(text: &str, prefix: &str) -> bool {
    text.starts_with(prefix)
}

// Validates if two strings are equal.
pub fn is_string_equal(s1: &str, s2: &str) -> bool {
    s1 == s2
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

#[cfg(test)]
#[path = "part_number_range_tests.rs"]
mod part_number_range_tests;
