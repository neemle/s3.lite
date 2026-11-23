//! Object key generation, sealing and unsealing, part keys and ETag sealing.
use hmac::KeyInit as _;
use crate::common::{EXT_KEY, ErrOf, text};
use hmac::{Hmac, Mac};
use s3lite_crypto::internal::crypto::{
    INSECURE_SEAL_ALGORITHM, ObjectKey, ObjectPath, SEAL_ALGORITHM, SealedKey, error, generate_iv,
    generate_key, is_e_tag_sealed, key, path_clean, path_join,
};
use base64::Engine as _;
use hmac::KeyInit as _;
use md5::Digest as _;
use rand::TryRng as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use sha2::{Digest, Sha256};
use std::io::Cursor;

fn fixed_key() -> ObjectKey {
    generate_key(&EXT_KEY, Some(&mut Cursor::new(vec![1u8; 32])))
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
    let (test_generate_key, second_key) = (generate_key(&EXT_KEY, None), generate_key(&EXT_KEY, None));
    assert!(test_generate_key != second_key);
    assert_ne!(generate_iv(None), generate_iv(None));
}

#[test]
fn generate_iv_reads_exactly_32_bytes_from_the_source() {
    let mut source = Cursor::new((0u8..40).collect::<Vec<u8>>());
    assert_eq!(generate_iv(Some(&mut source)).to_vec(), (0u8..32).collect::<Vec<u8>>());
    assert_eq!(source.position(), 32);
}

#[test]
fn seal_then_unseal_returns_the_object_key() {
    let key = fixed_key();
    let sealed = key.seal(&EXT_KEY, [3u8; 32], "SSE-C", ObjectPath { bucket: "bucket", object: "dir/object" });
    assert_eq!((sealed.algorithm.as_str(), sealed.iv), (SEAL_ALGORITHM, [3u8; 32]));
    let mut out = ObjectKey::default();
    out.unseal(&EXT_KEY, &sealed, "SSE-C", ObjectPath { bucket: "bucket", object: "dir/object" }).unwrap();
    assert!(out == key);
}

#[test]
fn sealing_is_bound_to_key_domain_and_path() {
    let sealed = fixed_key().seal(&EXT_KEY, [3u8; 32], "SSE-C", ObjectPath { bucket: "bucket", object: "object" });
    let cases: [(&[u8], &str, &str, &str); 4] = [
        (&[8u8; 32], "SSE-C", "bucket", "object"),
        (&EXT_KEY, "SSE-S3", "bucket", "object"),
        (&EXT_KEY, "SSE-C", "other", "object"),
        (&EXT_KEY, "SSE-C", "bucket", "other"),
    ];
    for (key, domain, bucket, object) in cases {
        let error = ObjectKey::default().unseal(key, &sealed, domain, ObjectPath { bucket, object }).err_of();
        assert!(text(&error).contains("secret key does not match"), "{domain}/{bucket}/{object}: {}", text(&error));
    }
}

#[test]
fn the_sealed_path_is_canonicalised_like_go_path_join() {
    let sealed = fixed_key().seal(&EXT_KEY, [3u8; 32], "SSE-S3", ObjectPath { bucket: "b", object: "a/./c/../d" });
    let mut out = ObjectKey::default();
    out.unseal(&EXT_KEY, &sealed, "SSE-S3", ObjectPath { bucket: "b", object: "a/d" }).expect("same canonical path");
    assert_eq!(path_join(&["b", "", "x//y"]), "b/x/y");
    assert_eq!((path_clean(""), path_clean("/../a"), path_clean("../a/..")), (".".to_string(), "/a".to_string(), "..".to_string()));
}

#[test]
fn flipping_any_sealed_byte_is_detected() {
    let sealed = fixed_key().seal(&EXT_KEY, [3u8; 32], "SSE-C", ObjectPath { bucket: "b", object: "o" });
    for i in 0..sealed.key.len() {
        let mut bad = sealed.clone();
        bad.key[i] ^= 0x01;
        assert!(ObjectKey::default().unseal(&EXT_KEY, &bad, "SSE-C", ObjectPath { bucket: "b", object: "o" }).is_err(), "key byte {i}");
    }
    let mut bad = sealed;
    bad.iv[0] ^= 0x80;
    assert!(ObjectKey::default().unseal(&EXT_KEY, &bad, "SSE-C", ObjectPath { bucket: "b", object: "o" }).is_err());
}

#[test]
fn an_unknown_seal_algorithm_is_refused() {
    let mut sealed = fixed_key().seal(&EXT_KEY, [3u8; 32], "SSE-C", ObjectPath { bucket: "b", object: "o" });
    sealed.algorithm = "ROT13".into();
    let error = ObjectKey::default().unseal(&EXT_KEY, &sealed, "SSE-C", ObjectPath { bucket: "b", object: "o" }).err_of();
    assert!(text(&error).contains("'ROT13' is not supported"), "{}", text(&error));
}

#[test]
fn legacy_dare_v1_sealed_keys_still_unseal() {
    let key = fixed_key();
    let iv = [5u8; 32];
    let mut sha = Sha256::new();
    sha.update(EXT_KEY);
    sha.update(iv);
    let cfg = s3lite_sio::Config { max_version: s3lite_sio::VERSION10, key: sha.finalize().to_vec(), ..Default::default() };
    let mut sealed_bytes = Vec::new();
    s3lite_sio::encrypt(&mut sealed_bytes, &mut &key.0[..], cfg).unwrap();
    let mut legacy = SealedKey { iv: iv, algorithm: INSECURE_SEAL_ALGORITHM.into(), ..Default::default() };
    legacy.key.copy_from_slice(&sealed_bytes);
    let mut out = ObjectKey::default();
    out.unseal(&EXT_KEY, &legacy, "SSE-C", ObjectPath { bucket: "any", object: "path" }).expect("legacy algorithm ignores the path");
    assert!(out == key);
}

#[test]
fn part_keys_are_distinct_and_deterministic() {
    let key = fixed_key();
    assert_eq!(key.derive_part_key(1), key.derive_part_key(1));
    assert_ne!(key.derive_part_key(1), key.derive_part_key(2));
    let mut mac = Hmac::<Sha256>::new_from_slice(&key.0).unwrap();
    mac.update(&7u32.to_le_bytes());
    assert_eq!(key.derive_part_key(7).to_vec(), mac.finalize().into_bytes().to_vec());
}

#[test]
fn etags_round_trip_and_empty_etags_stay_empty() {
    let key = fixed_key();
    let etag = [0xabu8; 16];
    let sealed = key.seal_e_tag(&etag);
    assert!(is_e_tag_sealed(&sealed) && sealed.len() > 16);
    assert_eq!(key.unseal_e_tag(&sealed).unwrap(), etag.to_vec());
    assert_eq!(key.seal_e_tag(&[]), Vec::<u8>::new());
    assert_eq!(key.unseal_e_tag(&etag).unwrap(), etag.to_vec(), "16 byte ETags are not sealed");
}

#[test]
fn a_sealed_etag_needs_the_right_object_key_and_is_tamper_evident() {
    let sealed = fixed_key().seal_e_tag(&[0xcdu8; 16]);
    assert!(generate_key(&EXT_KEY, None).unseal_e_tag(&sealed).is_err());
    let mut bad = sealed;
    let last = bad.len() - 1;
    bad[last] ^= 1;
    assert!(fixed_key().unseal_e_tag(&bad).is_err());
}

#[test]
fn path_join_and_clean_follow_go_path_semantics() {
    let joins: [(&[&str], &str); 7] = [
        (&[], ""),
        (&["", ""], ""),
        (&["b", "o"], "b/o"),
        (&["b", "", "x//y"], "b/x/y"),
        (&["b", "a/../.."], "."),
        (&["/b", "../../o"], "/o"),
        (&["b", "o/"], "b/o"),
    ];
    for (parts, want) in joins {
        assert_eq!(path_join(parts), want, "{parts:?}");
    }
    let cleans = [
        ("", "."),
        (".", "."),
        ("a/..", "."),
        ("../..", "../.."),
        ("../a/../..", "../.."),
        ("/..", "/"),
        ("/a/./b//c/..", "/a/b"),
        ("a/b/../../..", ".."),
    ];
    for (path, want) in cleans {
        assert_eq!(path_clean(path), want, "{path:?}");
    }
}
