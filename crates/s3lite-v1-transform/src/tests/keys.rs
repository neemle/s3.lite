use super::support::{
    AES, CHACHA, DARE_1, DARE_2, EXTERNAL, HERE, OBJECT_KEY, hmac, open_package, seal_package, transform,
};
use s3lite_ports::ports::transform::EncryptionFormat;
use s3lite_stored_model::{
    KeyBinding, ObjectAddress, SealAlgorithm, SealedField, SealedKey, SecretKey, SseKind, TransformError,
};
use sha2::{Digest, Sha256};

const IV: [u8; 32] = [0x33; 32];
const KINDS: [(SseKind, &str); 3] = [
    (SseKind::Customer, "SSE-C"),
    (SseKind::Managed, "SSE-S3"),
    (SseKind::Kms, "SSE-KMS"),
];

fn binding(kind: SseKind, address: ObjectAddress<'_>) -> KeyBinding<'_> {
    KeyBinding {
        kind,
        external: &EXTERNAL,
        address,
    }
}

fn sealing_key(domain: &str, path: &str) -> [u8; 32] {
    let parts: [&[u8]; 4] = [&IV, domain.as_bytes(), b"DAREv2-HMAC-SHA256", path.as_bytes()];
    hmac(&EXTERNAL.0, &parts)
}

#[test]
fn an_object_key_is_derived_from_the_external_key_and_random_bytes() {
    let random = [0x44u8; 32];
    let derived = transform().derive_object_key(&EXTERNAL, &random);
    assert_eq!(
        derived.0,
        hmac(&EXTERNAL.0, &[b"object-encryption-key generation", &random])
    );
}

#[test]
fn a_part_key_is_derived_from_the_object_key_and_the_part_number() {
    let derived = transform().part_key(&OBJECT_KEY, 258);
    assert_eq!(derived.0, hmac(&OBJECT_KEY.0, &[&[2, 1, 0, 0]]));
}

#[test]
fn every_kind_seals_one_package_under_its_own_sealing_key() {
    for (kind, domain) in KINDS {
        let sealed = transform()
            .seal_object_key(&binding(kind, HERE), &OBJECT_KEY, IV)
            .expect("seal");
        assert_eq!(sealed.algorithm, SealAlgorithm::DareHmacSha256);
        assert_eq!(sealed.iv, IV);
        let key = sealing_key(domain, "photos/2026/cat.txt");
        assert_eq!(open_package(&key, &sealed.sealed), OBJECT_KEY.0);
        let opened = transform()
            .open_object_key(&binding(kind, HERE), &sealed)
            .expect("open");
        assert_eq!(opened, OBJECT_KEY);
    }
}

#[test]
fn the_sealing_path_is_cleaned() {
    let cases = [
        ("photos", "a//./x/../c/", "photos/a/c"),
        ("photos", "/o", "photos/o"),
        ("photos", "", "photos"),
        ("", "o", "o"),
    ];
    for (bucket, object, path) in cases {
        let address = ObjectAddress { bucket, object };
        let sealed = transform()
            .seal_object_key(&binding(SseKind::Managed, address), &OBJECT_KEY, IV)
            .expect("seal");
        assert_eq!(
            open_package(&sealing_key("SSE-S3", path), &sealed.sealed),
            OBJECT_KEY.0,
            "{path}"
        );
    }
}

#[test]
fn a_path_that_climbs_above_its_start_is_refused() {
    let address = ObjectAddress {
        bucket: "photos",
        object: "../../other",
    };
    let climbing = binding(SseKind::Managed, address);
    let refused = Err(TransformError::Invalid("object path"));
    assert_eq!(transform().seal_object_key(&climbing, &OBJECT_KEY, IV), refused);
    let sealed = SealedKey {
        algorithm: SealAlgorithm::DareHmacSha256,
        iv: IV,
        sealed: [0; 64],
    };
    let opened = transform().open_object_key(&climbing, &sealed);
    assert_eq!(opened, Err(TransformError::Invalid("object path")));
}

#[test]
fn a_sealed_key_opens_only_where_and_how_it_was_sealed() {
    let sealed = transform()
        .seal_object_key(&binding(SseKind::Managed, HERE), &OBJECT_KEY, IV)
        .expect("seal");
    let moved = ObjectAddress {
        bucket: "photos",
        object: "2026/dog.txt",
    };
    let other_external = SecretKey([0x12; 32]);
    let mut other = binding(SseKind::Managed, HERE);
    other.external = &other_external;
    for wrong in [binding(SseKind::Managed, moved), binding(SseKind::Kms, HERE), other] {
        let opened = transform().open_object_key(&wrong, &sealed);
        assert_eq!(opened, Err(TransformError::NotAuthentic));
    }
}

fn legacy(version: u8, cipher: u8) -> SealedKey {
    let key: [u8; 32] = Sha256::new()
        .chain_update(EXTERNAL.0)
        .chain_update(IV)
        .finalize()
        .into();
    SealedKey {
        algorithm: SealAlgorithm::LegacyDareSha256,
        iv: IV,
        sealed: seal_package(version, cipher, &key, &OBJECT_KEY.0)
            .try_into()
            .expect("64 bytes"),
    }
}

#[test]
fn a_legacy_customer_key_opens_in_both_package_versions() {
    for (version, cipher) in [(DARE_1, AES), (DARE_2, CHACHA)] {
        let opened = transform().open_object_key(&binding(SseKind::Customer, HERE), &legacy(version, cipher));
        assert_eq!(opened, Ok(OBJECT_KEY));
    }
}

#[test]
fn the_legacy_algorithm_is_for_customer_keys_only() {
    for kind in [SseKind::Managed, SseKind::Kms] {
        let opened = transform().open_object_key(&binding(kind, HERE), &legacy(DARE_2, AES));
        assert_eq!(opened, Err(TransformError::Unsupported("legacy seal algorithm")));
    }
}

#[test]
fn the_current_algorithm_requires_the_current_package_version() {
    let key = sealing_key("SSE-C", "photos/2026/cat.txt");
    let sealed = SealedKey {
        algorithm: SealAlgorithm::DareHmacSha256,
        iv: IV,
        sealed: seal_package(DARE_1, AES, &key, &OBJECT_KEY.0)
            .try_into()
            .expect("64 bytes"),
    };
    let opened = transform().open_object_key(&binding(SseKind::Customer, HERE), &sealed);
    assert_eq!(opened, Err(TransformError::NotAuthentic));
}

#[test]
fn a_value_is_sealed_under_the_label_of_its_field() {
    let fields = [
        (SealedField::ETag, "SSE-etag"),
        (SealedField::Checksum, "object-checksum"),
        (SealedField::CompressionIndex, "compression-index"),
    ];
    for (field, label) in fields {
        let sealed = transform().seal_value(&OBJECT_KEY, field, b"value").expect("seal");
        let key = hmac(&OBJECT_KEY.0, &[label.as_bytes()]);
        assert_eq!(open_package(&key, &sealed), b"value");
        assert_eq!(
            transform().open_value(&OBJECT_KEY, field, &sealed),
            Ok(b"value".to_vec())
        );
    }
}

#[test]
fn an_empty_value_stays_empty() {
    let sealed = transform().seal_value(&OBJECT_KEY, SealedField::Checksum, b"");
    assert_eq!(sealed, Ok(Vec::new()));
    let opened = transform().open_value(&OBJECT_KEY, SealedField::Checksum, b"");
    assert_eq!(opened, Ok(Vec::new()));
}

#[test]
fn a_value_written_with_either_cipher_is_read() {
    let key = hmac(&OBJECT_KEY.0, &[b"object-checksum"]);
    for cipher in [AES, CHACHA] {
        let sealed = seal_package(DARE_2, cipher, &key, b"sum");
        let opened = transform().open_value(&OBJECT_KEY, SealedField::Checksum, &sealed);
        assert_eq!(opened, Ok(b"sum".to_vec()));
    }
}

#[test]
fn a_value_of_another_field_version_or_shape_is_not_authentic() {
    let sealed = transform()
        .seal_value(&OBJECT_KEY, SealedField::ETag, b"value")
        .expect("seal");
    let key = hmac(&OBJECT_KEY.0, &[b"SSE-etag"]);
    let older = seal_package(DARE_1, AES, &key, b"value");
    for wrong in [older, sealed[..sealed.len() - 1].to_vec(), vec![1, 2, 3]] {
        let opened = transform().open_value(&OBJECT_KEY, SealedField::ETag, &wrong);
        assert_eq!(opened, Err(TransformError::NotAuthentic));
    }
    let other = transform().open_value(&OBJECT_KEY, SealedField::Checksum, &sealed);
    assert_eq!(other, Err(TransformError::NotAuthentic));
}
