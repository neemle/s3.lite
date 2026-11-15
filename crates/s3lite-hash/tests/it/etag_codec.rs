//! `etag::{Parse, ETag, Multipart}`: textual form, classification and the multipart construction.
use super::common::*;
use s3lite_hash::internal::etag::{self, ETag};

const PART_A_MD5: &str = "74b87337454200d4d33f80c4663dc5e5"; // md5("aaaa")
const PART_B_MD5: &str = "65ba841e01d6db7733e90a5b7f9e6f80"; // md5("bbbb")
const TWO_PART_ETAG: &str = "c76df0106dd092005bd076cca185d7cd"; // md5(rawA || rawB)

fn tag(hex_md5: &str) -> ETag {
    ETag(hex::decode(hex_md5).unwrap())
}

#[test]
fn parse_accepts_plain_quoted_and_multipart_forms() {
    let plain = etag::Parse(DIGITS_MD5).unwrap();
    assert_eq!(plain, tag(DIGITS_MD5));
    assert_eq!(etag::Parse(&format!("\"{DIGITS_MD5}\"")).unwrap(), plain, "quotes are optional");
    let multi = etag::Parse(&format!("{DIGITS_MD5}-12")).unwrap();
    assert!(multi.IsMultipart());
    assert_eq!(multi.Parts(), 12);
    assert_eq!(multi.String(), format!("{DIGITS_MD5}-12"));
    assert_eq!(multi.0.len(), 16 + 3, "16 digest bytes plus the text \"-12\"");
}

#[test]
fn parse_rejects_malformed_input() {
    let bad = [
        "zz",                                   // not hex
        "abc",                                  // odd hex length
        "d41d8cd98f00b204e9800998ecf8427e-",    // empty part number
        "d41d8cd9-3",                           // short prefix
        "d41d8cd98f00b204e9800998ecf8427e-x",   // part number not numeric
        "d41d8cd98f00b204e9800998ecf8427e-1-2", // part number with a second dash
    ];
    for s in bad {
        assert!(etag::Parse(s).is_err(), "{s:?} must not parse");
    }
}

#[test]
fn strict_parsing_via_get_is_stricter_than_parse() {
    let long_hex = "00".repeat(40);
    assert_eq!(etag::Parse(&long_hex).unwrap().0.len(), 40, "non strict: an encrypted sized etag is fine");
    let mut h = s3lite_gostd::vendor::net_http::Header::new();
    h.insert("ETag".to_string(), vec![long_hex]);
    assert!(etag::Get(&h).is_err(), "strict: an S3 etag is exactly 128 bit");
    for suffix in ["0", "10001"] {
        let mut h = s3lite_gostd::vendor::net_http::Header::new();
        h.insert("ETag".to_string(), vec![format!("{DIGITS_MD5}-{suffix}")]);
        assert!(etag::Get(&h).is_err(), "part number {suffix} is outside 1..=10000");
    }
}

#[test]
fn lone_double_quote_is_an_error_not_a_panic() {
    // `"` both starts and ends with a quote; stripping both used to slice [1..0].
    assert!(etag::Parse("\"").is_err());
    assert_eq!(etag::Parse("\"\"").unwrap().0.len(), 0, "an empty quoted etag decodes to an empty digest");
}

#[test]
fn multipart_etag_is_md5_of_the_concatenated_part_digests() {
    let m = etag::Multipart(&[tag(PART_A_MD5), tag(PART_B_MD5)]);
    assert_eq!(m.String(), format!("{TWO_PART_ETAG}-2"));
    assert!(m.IsMultipart());
    assert_eq!(m.Parts(), 2);
    assert_eq!(m.Format(), m, "multipart etags are already S3 shaped");
}

#[test]
fn multipart_skips_nested_multipart_and_encrypted_etags_and_counts_only_used_parts() {
    let nested = etag::Multipart(&[tag(PART_A_MD5)]);
    let encrypted = ETag(vec![7u8; 40]);
    let m = etag::Multipart(&[tag(PART_A_MD5), nested, encrypted, tag(PART_B_MD5)]);
    assert_eq!(m.String(), format!("{TWO_PART_ETAG}-2"));
}

#[test]
fn multipart_of_nothing_is_empty() {
    assert!(etag::Multipart(&[]).0.is_empty());
}

#[test]
fn single_part_classification() {
    let e = tag(HELLO_MD5);
    assert!(!e.IsMultipart() && !e.IsEncrypted());
    assert_eq!(e.Parts(), 1);
    assert_eq!(e.String(), HELLO_MD5);
    assert_eq!(e.to_string(), HELLO_MD5);
    assert!(etag::Equal(&e, &tag(HELLO_MD5)));
    assert!(!etag::Equal(&e, &tag(EMPTY_MD5)));
}

#[test]
fn encrypted_etags_format_to_their_last_16_bytes() {
    let raw: Vec<u8> = (0u8..50).collect();
    let e = ETag(raw.clone());
    assert!(e.IsEncrypted());
    assert!(!e.IsMultipart(), "an encrypted etag may contain a dash byte");
    assert_eq!(e.Format().0, raw[34..].to_vec());
}

#[test]
fn decrypt_returns_unencrypted_etags_unchanged() {
    let e = tag(HELLO_MD5);
    assert_eq!(etag::Decrypt(b"unused key", e.clone()).unwrap(), e);
}

#[test]
fn decrypt_rejects_garbage_of_encrypted_size() {
    let key = [3u8; 32];
    let err = etag::Decrypt(&key, ETag(vec![0u8; 48])).expect_err("not a DARE stream");
    assert!(!err.to_string().is_empty());
}

fn dare_header(cipher: u8, payload: usize) -> Vec<u8> {
    let mut h = vec![0x10, cipher];
    h.extend_from_slice(&((payload - 1) as u16).to_le_bytes());
    h.extend_from_slice(&[0, 0, 0, 0]); // sequence number 0
    h.extend_from_slice(&[9, 8, 7, 6, 5, 4, 3, 2]); // nonce
    h
}

fn seal(key: &[u8], cipher: u8, plain: &[u8]) -> Vec<u8> {
    use aes_gcm::aead::{generic_array::GenericArray, Aead, KeyInit, Payload};
    use hmac::{Hmac, Mac};
    let mut mac = <Hmac<sha2::Sha256> as Mac>::new_from_slice(key).unwrap();
    mac.update(b"SSE-etag");
    let dek = mac.finalize().into_bytes();
    let header = dare_header(cipher, plain.len());
    let nonce = GenericArray::from_slice(&header[4..16]);
    let msg = Payload { msg: plain, aad: &header[0..4] };
    let sealed = match cipher {
        0 => aes_gcm::Aes256Gcm::new_from_slice(&dek).unwrap().encrypt(nonce, msg).unwrap(),
        _ => chacha20poly1305::ChaCha20Poly1305::new_from_slice(&dek).unwrap().encrypt(nonce, msg).unwrap(),
    };
    [header, sealed].concat()
}

#[test]
fn decrypt_opens_dare_packages_of_both_ciphers_and_rejects_tampering() {
    let key = [5u8; 32];
    let plain = hex::decode(DIGITS_MD5).unwrap();
    for cipher in [0u8, 1] {
        let sealed = seal(&key, cipher, &plain);
        assert!(ETag(sealed.clone()).IsEncrypted());
        assert_eq!(etag::Decrypt(&key, ETag(sealed.clone())).unwrap().String(), DIGITS_MD5);
        assert!(etag::Decrypt(&[6u8; 32], ETag(sealed.clone())).is_err(), "wrong key, cipher {cipher}");
        let mut flipped = sealed.clone();
        *flipped.last_mut().unwrap() ^= 1;
        assert!(etag::Decrypt(&key, ETag(flipped)).is_err(), "tampered tag, cipher {cipher}");
        assert!(etag::Decrypt(&key, ETag(sealed[..sealed.len() - 1].to_vec())).is_err(), "truncated, cipher {cipher}");
    }
}

#[test]
fn decrypt_reports_structural_errors_of_the_package() {
    let key = [5u8; 32];
    let mut unknown_cipher = dare_header(9, 1);
    unknown_cipher.extend_from_slice(&[0u8; 17 + 16]);
    let mut bad_version = unknown_cipher.clone();
    bad_version[0] = 0x33;
    let cases = [
        (unknown_cipher, "unsupported cipher suite"),
        (bad_version, "unsupported version"),
        ([dare_header(0, 1), vec![0u8; 16]].concat(), "unexpected EOF"),
        ([dare_header(0, 1), vec![0u8; 17]].concat(), "not authentic"),
    ];
    for (raw, want) in cases {
        let err = etag::Decrypt(&key, ETag(raw)).expect_err(want);
        assert!(err.to_string().contains(want), "{err} should mention {want}");
    }
}
