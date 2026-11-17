//! Object key generation, sealing and unsealing, part keys and ETag sealing.
use hmac::KeyInit as _;
use super::common::*;
use hmac::{Hmac, Mac};
use s3lite_crypto::internal::crypto::*;
use sha2::{Digest, Sha256};
use std::io::Cursor;

fn fixed_key() -> ObjectKey {
    GenerateKey(&EXT_KEY, Some(&mut Cursor::new(vec![1u8; 32])))
}

#[test]
fn generate_key_is_hmac_of_the_label_and_the_nonce() {
    let mut mac = Hmac::<Sha256>::new_from_slice(&EXT_KEY).unwrap();
    mac.update(b"object-encryption-key generation");
    mac.update(&[1u8; 32]);
    assert_eq!(fixed_key().0.to_vec(), mac.finalize().into_bytes().to_vec());
}

#[test]
fn generate_key_from_the_system_source_is_unique() {
    let (a, b) = (GenerateKey(&EXT_KEY, None), GenerateKey(&EXT_KEY, None));
    assert!(a != b);
    assert_ne!(GenerateIV(None), GenerateIV(None));
}

#[test]
fn generate_iv_reads_exactly_32_bytes_from_the_source() {
    let mut src = Cursor::new((0u8..40).collect::<Vec<u8>>());
    assert_eq!(GenerateIV(Some(&mut src)).to_vec(), (0u8..32).collect::<Vec<u8>>());
    assert_eq!(src.position(), 32);
}

#[test]
fn seal_then_unseal_returns_the_object_key() {
    let key = fixed_key();
    let sealed = key.Seal(&EXT_KEY, [3u8; 32], "SSE-C", "bucket", "dir/object");
    assert_eq!((sealed.Algorithm.as_str(), sealed.IV), (SealAlgorithm, [3u8; 32]));
    let mut out = ObjectKey::default();
    out.Unseal(&EXT_KEY, &sealed, "SSE-C", "bucket", "dir/object").unwrap();
    assert!(out == key);
}

#[test]
fn sealing_is_bound_to_key_domain_and_path() {
    let sealed = fixed_key().Seal(&EXT_KEY, [3u8; 32], "SSE-C", "bucket", "object");
    let cases: [(&[u8], &str, &str, &str); 4] = [
        (&[8u8; 32], "SSE-C", "bucket", "object"),
        (&EXT_KEY, "SSE-S3", "bucket", "object"),
        (&EXT_KEY, "SSE-C", "other", "object"),
        (&EXT_KEY, "SSE-C", "bucket", "other"),
    ];
    for (key, domain, bucket, object) in cases {
        let err = ObjectKey::default().Unseal(key, &sealed, domain, bucket, object).err_of();
        assert!(text(&err).contains("secret key does not match"), "{domain}/{bucket}/{object}: {}", text(&err));
    }
}

#[test]
fn the_sealed_path_is_canonicalised_like_go_path_join() {
    let sealed = fixed_key().Seal(&EXT_KEY, [3u8; 32], "SSE-S3", "b", "a/./c/../d");
    let mut out = ObjectKey::default();
    out.Unseal(&EXT_KEY, &sealed, "SSE-S3", "b", "a/d").expect("same canonical path");
    assert_eq!(path_Join(&["b", "", "x//y"]), "b/x/y");
    assert_eq!((path_Clean(""), path_Clean("/../a"), path_Clean("../a/..")), (".".to_string(), "/a".to_string(), "..".to_string()));
}

#[test]
fn flipping_any_sealed_byte_is_detected() {
    let sealed = fixed_key().Seal(&EXT_KEY, [3u8; 32], "SSE-C", "b", "o");
    for i in 0..sealed.Key.len() {
        let mut bad = sealed.clone();
        bad.Key[i] ^= 0x01;
        assert!(ObjectKey::default().Unseal(&EXT_KEY, &bad, "SSE-C", "b", "o").is_err(), "key byte {i}");
    }
    let mut bad = sealed.clone();
    bad.IV[0] ^= 0x80;
    assert!(ObjectKey::default().Unseal(&EXT_KEY, &bad, "SSE-C", "b", "o").is_err());
}

#[test]
fn an_unknown_seal_algorithm_is_refused() {
    let mut sealed = fixed_key().Seal(&EXT_KEY, [3u8; 32], "SSE-C", "b", "o");
    sealed.Algorithm = "ROT13".into();
    let err = ObjectKey::default().Unseal(&EXT_KEY, &sealed, "SSE-C", "b", "o").err_of();
    assert!(text(&err).contains("'ROT13' is not supported"), "{}", text(&err));
}

#[test]
fn legacy_dare_v1_sealed_keys_still_unseal() {
    let key = fixed_key();
    let iv = [5u8; 32];
    let mut sha = Sha256::new();
    sha.update(EXT_KEY);
    sha.update(iv);
    let cfg = s3lite_sio::Config { MaxVersion: s3lite_sio::Version10, Key: sha.finalize().to_vec(), ..Default::default() };
    let sealed_bytes = s3lite_sio::EncryptBuffer(Vec::new(), key.0, cfg).unwrap();
    let mut legacy = SealedKey { IV: iv, Algorithm: InsecureSealAlgorithm.into(), ..Default::default() };
    legacy.Key.copy_from_slice(&sealed_bytes);
    let mut out = ObjectKey::default();
    out.Unseal(&EXT_KEY, &legacy, "SSE-C", "any", "path").expect("legacy algorithm ignores the path");
    assert!(out == key);
}

#[test]
fn part_keys_are_distinct_and_deterministic() {
    let key = fixed_key();
    assert_eq!(key.DerivePartKey(1), key.DerivePartKey(1));
    assert_ne!(key.DerivePartKey(1), key.DerivePartKey(2));
    let mut mac = Hmac::<Sha256>::new_from_slice(&key.0).unwrap();
    mac.update(&7u32.to_le_bytes());
    assert_eq!(key.DerivePartKey(7).to_vec(), mac.finalize().into_bytes().to_vec());
}

#[test]
fn etags_round_trip_and_empty_etags_stay_empty() {
    let key = fixed_key();
    let etag = [0xabu8; 16];
    let sealed = key.SealETag(&etag);
    assert!(IsETagSealed(&sealed) && sealed.len() > 16);
    assert_eq!(key.UnsealETag(&sealed).unwrap(), etag.to_vec());
    assert_eq!(key.SealETag(&[]), Vec::<u8>::new());
    assert_eq!(key.UnsealETag(&etag).unwrap(), etag.to_vec(), "16 byte ETags are not sealed");
}

#[test]
fn a_sealed_etag_needs_the_right_object_key_and_is_tamper_evident() {
    let sealed = fixed_key().SealETag(&[0xcdu8; 16]);
    assert!(GenerateKey(&EXT_KEY, None).UnsealETag(&sealed).is_err());
    let mut bad = sealed.clone();
    let last = bad.len() - 1;
    bad[last] ^= 1;
    assert!(fixed_key().UnsealETag(&bad).is_err());
}
