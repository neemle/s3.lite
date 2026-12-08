//! The object key: how it is derived, how it is sealed to a bucket/object path, and how an ETag is sealed.
use super::*;
use sha2::Digest as _;

fn hmac_of(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = hmac_sha256(key);
    for part in parts {
        mac.update(part);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&mac.finalize().into_bytes());
    out
}

#[test]
fn path_join_drops_the_empty_elements_and_cleans_the_result() {
    assert_eq!(path_join(&[]), "");
    assert_eq!(path_join(&["", ""]), "", "empty elements never leave a separator");
    assert_eq!(path_join(&["bucket", "dir/object"]), "bucket/dir/object");
    assert_eq!(path_join(&["bucket", "", "object"]), "bucket/object");
    assert_eq!(path_join(&["bucket", "..", "object"]), "object", "the '..' climbs out of the bucket, exactly as path.Clean does");
    assert_eq!(path_join(&["..", "object"]), "../object", "a relative path keeps its '..'");
}

#[test]
fn path_clean_follows_the_reference_path_semantics() {
    assert_eq!(path_clean(""), ".", "the empty path is the current directory");
    assert_eq!(path_clean("."), ".", "a relative path that collapses is '.'");
    assert_eq!(path_clean("./a/./b"), "a/b", "'.' segments and duplicate separators disappear");
    assert_eq!(path_clean("a/.."), ".");
    assert_eq!(path_clean("/"), "/");
    assert_eq!(path_clean("/a/b/../c"), "/a/c");
    assert_eq!(path_clean("/a/../.."), "/", "a rooted path never climbs above the root");
    assert_eq!(path_clean("a/../.."), "..", "a relative path keeps exactly the climbs it could not take");
    assert_eq!(path_clean("b/../../a"), "../a");
}

#[test]
fn the_zero_object_key_is_the_default() {
    assert_eq!(ObjectKey::default().0, [0u8; 32]);
    assert_eq!(SealedKey::default().key, [0u8; 64]);
    assert_eq!(SealedKey::default().iv, [0u8; 32]);
    assert_eq!(SealedKey::default().algorithm, "");
}

#[test]
fn an_object_key_is_the_hmac_of_the_label_and_the_drawn_randomness() {
    let nonce = [3u8; 32];
    let mut reader = std::io::Cursor::new(nonce.to_vec());
    let key = generate_key(&[1u8; 32], Some(&mut reader));
    assert_eq!(key.0, hmac_of(&[1u8; 32], &[b"object-encryption-key generation", &nonce]));

    let mut other_nonce = std::io::Cursor::new([4u8; 32].to_vec());
    assert_ne!(generate_key(&[1u8; 32], Some(&mut other_nonce)).0, key.0, "another nonce gives another key");

    let mut same_nonce = std::io::Cursor::new(nonce.to_vec());
    assert_ne!(generate_key(&[2u8; 32], Some(&mut same_nonce)).0, key.0, "another external key gives another key");
}

#[test]
fn without_a_reader_the_operating_system_randomness_is_used() {
    let first = generate_key(&[1u8; 32], None);
    let second = generate_key(&[1u8; 32], None);
    assert_ne!(first.0, second.0, "two draws cannot give the same key");
}

#[test]
fn an_iv_is_read_from_the_given_source_or_drawn_from_the_system() {
    let mut reader = std::io::Cursor::new([9u8; 32].to_vec());
    assert_eq!(generate_iv(Some(&mut reader)), [9u8; 32]);
    assert_ne!(generate_iv(None), generate_iv(None), "without a source the system draws fresh randomness");
}

#[test]
#[should_panic]
fn an_external_key_that_is_not_256_bits_is_a_critical_error() {
    generate_key(&[1u8; 31], None);
}

#[test]
#[should_panic]
fn a_randomness_source_that_cannot_deliver_32_bytes_is_a_critical_error() {
    let mut short = std::io::Cursor::new(vec![0u8; 4]);
    generate_key(&[1u8; 32], Some(&mut short));
}

#[test]
#[should_panic]
fn an_iv_source_that_cannot_deliver_32_bytes_is_a_critical_error() {
    let mut short = std::io::Cursor::new(vec![0u8; 4]);
    generate_iv(Some(&mut short));
}

#[test]
#[should_panic]
fn sealing_needs_a_256_bit_external_key() {
    ObjectKey([1u8; 32]).seal(&[0u8; 16], [0u8; 32], "SSE-C", ObjectPath { bucket: "bucket", object: "object" });
}

#[test]
fn a_sealed_key_binds_the_object_key_to_the_external_key_the_domain_and_the_path() {
    let object_key = ObjectKey([9u8; 32]);
    let sealed = object_key.seal(&[1u8; 32], [2u8; 32], "SSE-C", ObjectPath { bucket: "bucket", object: "dir/object" });
    assert_eq!(sealed.algorithm, SEAL_ALGORITHM);
    assert_eq!(sealed.iv, [2u8; 32]);
    assert_ne!(&sealed.key[..32], object_key.0.as_slice(), "the object key is not stored in the clear");

    let path = ObjectPath { bucket: "bucket", object: "dir/object" };
    let mut unsealed = ObjectKey::default();
    unsealed.unseal(&[1u8; 32], &sealed, "SSE-C", path).expect("the same key, domain and path");
    assert_eq!(unsealed.0, object_key.0);

    for (domain, path, ext_key, what) in [
        ("SSE-S3", path, [1u8; 32].as_slice(), "another domain"),
        ("SSE-C", ObjectPath { bucket: "other", object: "dir/object" }, [1u8; 32].as_slice(), "another bucket"),
        ("SSE-C", ObjectPath { bucket: "bucket", object: "other" }, [1u8; 32].as_slice(), "another object"),
        ("SSE-C", path, [8u8; 32].as_slice(), "another external key"),
    ] {
        let error = unsealed.unseal(ext_key, &sealed, domain, path).expect_err(what);
        assert_eq!(error.to_string(), SseError::SecretKeyMismatch.to_string(), "{what} must not unseal");
    }
}

#[test]
fn a_stored_key_that_names_the_legacy_algorithm_uses_the_sha256_derived_sealing_key() {
    let object_key = ObjectKey([9u8; 32]);
    let mut sha = Sha256::new();
    sha.update([1u8; 32]);
    sha.update([2u8; 32]);
    let mut package: Vec<u8> = Vec::new();
    let mut source = std::io::Cursor::new(object_key.0.to_vec());
    sio::encrypt(&mut package, &mut source, sio::Config { key: sha.finalize().to_vec(), ..Default::default() }).expect("one 64 byte package");

    // The metadata layer only accepts a 64 byte sealed key, so a legacy object is read with the SHA256 derived key.
    let sealed = SealedKey { key: <[u8; 64]>::try_from(package).expect("one package"), iv: [2u8; 32], algorithm: INSECURE_SEAL_ALGORITHM.to_string() };
    let mut unsealed = ObjectKey::default();
    unsealed.unseal(&[1u8; 32], &sealed, "SSE-C", ObjectPath { bucket: "bucket", object: "object" }).expect("the legacy sealing key");
    assert_eq!(unsealed.0, object_key.0);

    let error = unsealed.unseal(&[8u8; 32], &sealed, "SSE-C", ObjectPath { bucket: "bucket", object: "object" }).expect_err("another external key");
    assert_eq!(error.to_string(), SseError::SecretKeyMismatch.to_string());
}

#[test]
fn a_sealed_key_with_an_unknown_algorithm_is_refused() {
    let sealed = SealedKey { key: [0u8; 64], iv: [0u8; 32], algorithm: "DAREv3-HMAC-SHA256".to_string() };
    let error = ObjectKey::default().unseal(&[1u8; 32], &sealed, "SSE-C", ObjectPath { bucket: "bucket", object: "object" }).expect_err("an unknown algorithm");
    assert_eq!(error.to_string(), "The sealing algorithm 'DAREv3-HMAC-SHA256' is not supported");
}

#[test]
fn every_part_of_an_object_gets_its_own_key() {
    let object_key = ObjectKey([5u8; 32]);
    assert_eq!(object_key.derive_part_key(7), hmac_of(&object_key.0, &[&7u32.to_le_bytes()]));
    assert_ne!(object_key.derive_part_key(7), object_key.derive_part_key(8));
    assert_ne!(object_key.derive_part_key(7), object_key.0, "a part key is not the object key");
}

#[test]
fn an_empty_etag_is_never_sealed() {
    assert_eq!(ObjectKey([5u8; 32]).seal_e_tag(b""), Vec::<u8>::new(), "the backend may pick an empty ETag itself");
}

#[test]
fn a_sealed_etag_comes_back_only_with_the_same_object_key() {
    let object_key = ObjectKey([5u8; 32]);
    let etag = b"d41d8cd98f00b204e9800998ecf8427e";
    let sealed = object_key.seal_e_tag(etag);
    assert!(is_e_tag_sealed(&sealed), "a sealed ETag is longer than 16 bytes");
    assert_ne!(sealed, etag.to_vec());
    assert_eq!(object_key.unseal_e_tag(&sealed).expect("the same object key"), etag.to_vec());

    let error = ObjectKey([6u8; 32]).unseal_e_tag(&sealed).expect_err("another object key");
    assert!(!error.to_string().is_empty(), "the DARE failure is reported");
}

#[test]
fn an_etag_of_16_bytes_or_less_is_taken_as_it_is() {
    let object_key = ObjectKey([5u8; 32]);
    assert_eq!(object_key.unseal_e_tag(b"0123456789abcdef").expect("not sealed"), b"0123456789abcdef".to_vec());
    assert_eq!(object_key.unseal_e_tag(b"short").expect("not sealed"), b"short".to_vec());
    assert_eq!(object_key.unseal_e_tag(b"").expect("nothing to unseal"), Vec::<u8>::new());
}
#[test]
fn a_double_dot_never_walks_above_the_root_it_starts_at() {
    assert_eq!(path_clean("../.."), "../..", "a relative path keeps the two levels it cannot leave");
    assert_eq!(path_clean("../../a"), "../../a");
    assert_eq!(path_clean("/../.."), "/", "an absolute path cannot leave its root");
}
