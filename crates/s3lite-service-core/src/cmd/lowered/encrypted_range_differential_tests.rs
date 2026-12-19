//! The range of the encrypted stream and the ETag forms of encrypted objects, worked out by the transformation,
//! against the translated code on the same inputs; and the inputs the two answer differently.

use super::encrypted_object_range::{EncryptedRange, encrypted_range, try_decrypt_e_tag};
use super::{legacy_range, legacy_range_etag};
use s3lite_crypto::internal::crypto;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo, ObjectPartInfo};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

/// An object key of this test process: the tests write no key down.
fn fresh_key(label: &str) -> crypto::ObjectKey {
    crypto::ObjectKey(Sha256::digest(format!("{label} {}", std::process::id())).into())
}

fn fields(range: &EncryptedRange) -> (i64, i64, i64, u32, usize) {
    (range.enc_off, range.enc_length, range.skip_len, range.seq_number, range.part_start)
}

/// An object sealed with a customer key of parts of these plain sizes; one size is a single part object.
fn sealed(plain_sizes: &[u64]) -> ObjectInfo {
    let mut user_defined = HashMap::new();
    user_defined.insert(crypto::META_SEALED_KEY_SSEC.to_string(), "sealed".to_string());
    let stored: Vec<i64> = plain_sizes.iter().map(|size| s3lite_sio::encrypted_size(*size).unwrap() as i64).collect();
    let mut object = ObjectInfo { size: stored.iter().sum(), user_defined, ..Default::default() };
    if plain_sizes.len() > 1 {
        object.user_defined.insert(crypto::META_MULTIPART.to_string(), String::new());
        object.e_tag = format!("{}-{}", "0123456789abcdef".repeat(2), plain_sizes.len());
        object.parts = stored
            .iter()
            .zip(plain_sizes)
            .enumerate()
            .map(|(at, (size, plain))| ObjectPartInfo { number: at + 1, size: *size, actual_size: *plain as i64, ..Default::default() })
            .collect();
    }
    object
}

#[test]
fn the_range_of_the_encrypted_stream_is_the_one_the_translated_code_finds() {
    const PACKAGE: u64 = 65_536;
    for plain_sizes in [vec![200_000], vec![70_000, 10, 130_000], vec![PACKAGE, PACKAGE], vec![1, 1, 1], vec![PACKAGE + 1, 2 * PACKAGE - 1, 5]] {
        let object = sealed(&plain_sizes);
        let total: u64 = plain_sizes.iter().sum();
        let mut points: Vec<u64> = vec![0, 1, total - 1];
        let mut edge = 0;
        for size in &plain_sizes {
            edge += size;
            points.extend([edge.saturating_sub(1), edge, edge + 1]);
            points.extend([edge.saturating_sub(PACKAGE), edge.saturating_sub(PACKAGE + 1), edge.saturating_sub(PACKAGE - 1)]);
        }
        points.extend((0..total).step_by(PACKAGE as usize));
        points.retain(|point| *point < total);
        for start in &points {
            for end in points.iter().filter(|end| *end >= start) {
                let range = HTTPRangeSpec { is_suffix_length: false, start: *start as i64, end: *end as i64 };
                let new = encrypted_range(&object, Some(&range)).unwrap();
                let sizes: Vec<i64> = plain_sizes.iter().map(|size| *size as i64).collect();
                let old = legacy_range::locate_encrypted_range(&sizes, *start as i64, (*end - *start) as i64 + 1);
                assert_eq!(fields(&new), fields(&old), "{plain_sizes:?} {start}..={end}");
            }
        }
    }
}

#[test]
fn a_range_of_nothing_or_outside_the_object_is_refused() {
    let object = sealed(&[200_000]);
    let refused = |range: HTTPRangeSpec| encrypted_range(&object, Some(&range)).err().map(|error| format!("{error:#}")).unwrap();
    let outside = HTTPRangeSpec { is_suffix_length: false, start: 200_000, end: 200_010 };
    assert!(encrypted_range(&object, Some(&outside)).is_err());
    // the last 0 bytes, and a range that ends before it starts: nothing to read
    assert!(refused(HTTPRangeSpec { is_suffix_length: true, start: 0, end: -1 }).contains("range outside the object"));
    assert!(refused(HTTPRangeSpec { is_suffix_length: false, start: 10, end: 5 }).contains("range outside the object"));
    assert!(refused(HTTPRangeSpec { is_suffix_length: false, start: -5, end: 3 }).contains("before the object"));
}

#[test]
fn the_size_of_a_part_that_cannot_be_stored_is_tampering() {
    let mut object = sealed(&[200_000]);
    object.size = -1;
    let range = HTTPRangeSpec { is_suffix_length: false, start: 0, end: 10 };
    let error = encrypted_range(&object, Some(&range)).err().unwrap();
    assert!(s3lite_errkit::has(&error, &s3lite_types::reloc::api_errors::TamperError::ObjectTampered), "{error:#}");
}

fn corpus(key: &crypto::ObjectKey) -> Vec<String> {
    let sealed_by_other = hex::encode(fresh_key("another key").seal_e_tag(&[0xcd; 16]));
    vec![
        hex::encode(key.seal_e_tag(&[0xab; 16])),
        hex::encode(key.seal_e_tag(&[])),
        sealed_by_other,
        "not hex".to_string(),
        "ab".repeat(40),
        format!("{}{}", "11".repeat(4), "cd".repeat(16)),
        "0123456789abcdef0123456789abcdef".to_string(),
        "0123456789ABCDEF0123456789ABCDEF".to_string(),
        "ABCDEF".to_string(),
        "ab".repeat(16),
        "ab".repeat(17),
        "0123456789abcdef0123456789abcdef-3".to_string(),
        "z".repeat(40),
        String::new(),
    ]
}

#[test]
fn the_etag_shown_for_a_sealed_one_is_the_one_the_translated_code_shows() {
    let key = fresh_key("object key");
    for stored in corpus(&key) {
        for (keys, is_sses3) in [(&key.0[..], true), (&key.0[..], false), (&key.0[..16], true), (&[][..], false)] {
            let old = legacy_range_etag::try_decrypt_e_tag(keys, &stored, is_sses3);
            assert_eq!(try_decrypt_e_tag(keys, &stored, is_sses3), old, "{stored} {} {is_sses3}", keys.len());
        }
    }
}

#[test]
fn the_etag_of_a_customer_or_kms_object_is_cut_to_its_last_32_characters_whatever_the_text() {
    // a trusted replica may keep the ETag of its source, `<md5>-3`, on an object that is not marked multipart
    let texts = ["0123456789abcdef0123456789abcdef-3".to_string(), "z".repeat(40), "not hex".to_string(), "ab".repeat(40), String::new()];
    for text in &texts {
        let old = legacy_range_etag::try_decrypt_e_tag(&[], text, false);
        assert_eq!(try_decrypt_e_tag(&[], text, false), old, "{text}");
        assert_eq!(old, text.get(text.len().saturating_sub(32)..).unwrap(), "{text}");
    }
    assert_eq!(try_decrypt_e_tag(&[], "0123456789abcdef0123456789abcdef-3", false), "23456789abcdef0123456789abcdef-3");
}

fn stored_parts(sizes: &[i64]) -> ObjectInfo {
    let mut object = sealed(&[1, 1]);
    object.parts = sizes
        .iter()
        .enumerate()
        .map(|(at, size)| ObjectPartInfo { number: at + 1, size: *size, ..Default::default() })
        .collect();
    object.size = sizes.iter().fold(0i64, |total, size| total.saturating_add(*size));
    object
}

#[test]
fn the_stored_sizes_of_the_parts_must_fit_in_an_i64_together() {
    // the largest stream the format holds, twice (it fits), and as many of them that their plain sizes still fit in an i64
    // (32 767 of 2^48 bytes) but the stored sizes, 2^37 bytes more each, do not
    let largest = (1i64 << 48) + 32 * (1i64 << 32);
    let first = HTTPRangeSpec { is_suffix_length: false, start: 0, end: 0 };
    let fits = encrypted_range(&stored_parts(&[largest, largest]), Some(&first)).unwrap();
    assert_eq!((fits.enc_off, fits.part_start), (0, 0));
    let last = HTTPRangeSpec { is_suffix_length: true, start: -1, end: -1 };
    let end = encrypted_range(&stored_parts(&[largest, largest]), Some(&last)).unwrap();
    assert_eq!((end.part_start, end.enc_off > largest), (1, true));
    let error = encrypted_range(&stored_parts(&vec![largest; 32_760]), Some(&first)).err().unwrap();
    assert!(s3lite_errkit::has(&error, &s3lite_types::reloc::api_errors::TamperError::ObjectTampered), "{error:#}");
}
