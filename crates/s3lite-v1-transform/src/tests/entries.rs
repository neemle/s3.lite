use super::support::{entries, transform, transform_named};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use s3lite_ports::ports::transform::EncryptionFormat;
use s3lite_stored_model::{
    EncryptionRecord, Entries, KmsContext, KmsDataKey, SealAlgorithm, SealedKey, SseKind, TransformError,
};

const PREFIX: &str = "X-S3lite-Internal-";
const IV: &str = "Server-Side-Encryption-Iv";
const ALGORITHM: &str = "Server-Side-Encryption-Seal-Algorithm";
const CUSTOMER: &str = "Server-Side-Encryption-Sealed-Key";
const MANAGED: &str = "Server-Side-Encryption-S3-Sealed-Key";
const KMS: &str = "Server-Side-Encryption-Kms-Sealed-Key";
const KEY_ID: &str = "Server-Side-Encryption-S3-Kms-Key-Id";
const DATA_KEY: &str = "Server-Side-Encryption-S3-Kms-Sealed-Key";
const CONTEXT: &str = "Server-Side-Encryption-Context";
const MULTIPART: &str = "Encrypted-Multipart";

fn record(kind: SseKind) -> EncryptionRecord {
    let data_key = KmsDataKey {
        key_id: "my-key".to_string(),
        ciphertext: vec![9; 76],
    };
    EncryptionRecord {
        kind,
        key: SealedKey {
            algorithm: SealAlgorithm::DareHmacSha256,
            iv: [1; 32],
            sealed: [2; 64],
        },
        data_key: (kind != SseKind::Customer).then_some(data_key),
        context: None,
        multipart: false,
    }
}

fn named(prefix: &str, pairs: &[(&str, String)]) -> Entries {
    let owned = |(name, value): &(&str, String)| (format!("{prefix}{name}").into_bytes(), value.clone().into_bytes());
    pairs.iter().map(owned).collect()
}

fn base(sealed_name: &'static str) -> Vec<(&'static str, String)> {
    vec![
        (IV, STANDARD.encode([1; 32])),
        (ALGORITHM, "DAREv2-HMAC-SHA256".to_string()),
        (sealed_name, STANDARD.encode([2; 64])),
    ]
}

fn data_key_entries() -> Vec<(&'static str, String)> {
    vec![(KEY_ID, "my-key".to_string()), (DATA_KEY, STANDARD.encode([9; 76]))]
}

fn read(stored: &Entries) -> Result<Option<EncryptionRecord>, TransformError> {
    transform().read_encryption(stored)
}

/// A key service record sealed under `sealed_name`, with the entry `name` replaced or, without a value, removed.
fn changed(sealed_name: &'static str, name: &str, value: Option<&str>) -> Entries {
    let mut pairs = base(sealed_name);
    pairs.extend(data_key_entries());
    pairs.retain(|(present, _)| *present != name);
    let mut stored = named(PREFIX, &pairs);
    if let Some(value) = value {
        stored.push((format!("{PREFIX}{name}").into_bytes(), value.as_bytes().to_vec()));
    }
    stored
}

#[test]
fn a_version_without_encryption_entries_is_not_encrypted() {
    let other = entries(&[
        ("X-S3lite-Internal-actual-size", "5"),
        ("etag", "x"),
        ("no-prefix", "y"),
    ]);
    assert_eq!(read(&other), Ok(None));
    assert_eq!(read(&vec![(vec![0xFF, 0xFE], Vec::new())]), Ok(None));
}

#[test]
fn a_client_key_record_holds_no_key_service_entries() {
    let written = transform()
        .encryption_entries(&record(SseKind::Customer))
        .expect("entries");
    assert_eq!(written, named(PREFIX, &base(CUSTOMER)));
    assert_eq!(read(&written), Ok(Some(record(SseKind::Customer))));
}

#[test]
fn a_key_service_record_names_its_data_key() {
    for (kind, name) in [(SseKind::Managed, MANAGED), (SseKind::Kms, KMS)] {
        let written = transform().encryption_entries(&record(kind)).expect("entries");
        let mut wanted = base(name);
        wanted.extend(data_key_entries());
        assert_eq!(written, named(PREFIX, &wanted));
        assert_eq!(read(&written), Ok(Some(record(kind))));
    }
}

#[test]
fn a_client_context_and_the_multipart_marker_are_written_after_the_keys() {
    let mut given = record(SseKind::Kms);
    given.context = Some(KmsContext::from([("team".to_string(), "a".to_string())]));
    given.multipart = true;
    let written = transform().encryption_entries(&given).expect("entries");
    let mut wanted = base(KMS);
    wanted.extend(data_key_entries());
    wanted.push((CONTEXT, STANDARD.encode(r#"{"team":"a"}"#)));
    wanted.push((MULTIPART, String::new()));
    assert_eq!(written, named(PREFIX, &wanted));
    assert_eq!(read(&written), Ok(Some(given)));
}

#[test]
fn an_empty_client_context_is_not_written() {
    let mut given = record(SseKind::Kms);
    given.context = Some(KmsContext::new());
    let written = transform().encryption_entries(&given).expect("entries");
    assert_eq!(written.len(), 5);
}

#[test]
fn the_alternate_naming_writes_its_prefix_and_either_name_is_read_in_the_capitalised_form() {
    let alternate = transform_named("minio", "Minio");
    let written = alternate
        .encryption_entries(&record(SseKind::Customer))
        .expect("entries");
    assert_eq!(written, named("X-Minio-Internal-", &base(CUSTOMER)));
    for prefix in ["X-S3lite-Internal-", "X-Minio-Internal-"] {
        let stored = named(prefix, &base(CUSTOMER));
        assert_eq!(read(&stored), Ok(Some(record(SseKind::Customer))), "{prefix}");
        assert_eq!(alternate.read_encryption(&stored), read(&stored), "{prefix}");
    }
}

#[test]
fn an_encryption_entry_of_any_other_casing_is_not_read() {
    let others = [
        "x-s3lite-internal-",
        "x-minio-internal-",
        "X-MINIO-Internal-",
        "X-s3lite-Internal-",
        "X-S3lite-internal-",
    ];
    for prefix in others {
        assert_eq!(read(&named(prefix, &base(CUSTOMER))), Ok(None), "{prefix}");
    }
    let mut stored = named("x-s3lite-internal-", &[(IV, "not base64".to_string())]);
    stored.extend(named(PREFIX, &base(CUSTOMER)));
    assert_eq!(read(&stored), Ok(Some(record(SseKind::Customer))));
}

#[test]
fn of_two_names_the_default_one_is_read_whatever_is_configured() {
    let mut stored = named("X-Minio-Internal-", &[(IV, "not base64".to_string())]);
    stored.extend(named(PREFIX, &base(CUSTOMER)));
    let alternate = transform_named("minio", "Minio");
    let wanted = Ok(Some(record(SseKind::Customer)));
    assert_eq!(alternate.read_encryption(&stored), wanted);
    assert_eq!(read(&stored), wanted);
}

#[test]
fn without_the_default_name_the_first_key_in_byte_order_is_read() {
    let mut stored = named("X-Minio-Internal-", &[(IV, "not base64".to_string())]);
    stored.extend(named("X-Acme-Internal-", &base(CUSTOMER)));
    let alternate = transform_named("minio", "Minio");
    let wanted = Ok(Some(record(SseKind::Customer)));
    assert_eq!(alternate.read_encryption(&stored), wanted);
    stored.reverse();
    assert_eq!(alternate.read_encryption(&stored), wanted);
}

#[test]
fn a_key_service_record_may_name_no_data_key() {
    for (kind, name) in [(SseKind::Managed, MANAGED), (SseKind::Kms, KMS)] {
        let mut wanted = record(kind);
        wanted.data_key = None;
        assert_eq!(read(&named(PREFIX, &base(name))), Ok(Some(wanted)));
    }
}

#[test]
fn the_kind_follows_the_sealed_key_in_the_stated_order() {
    let mut pairs = base(KMS);
    pairs.extend(data_key_entries());
    pairs.push((MANAGED, STANDARD.encode([3; 64])));
    pairs.push((CUSTOMER, STANDARD.encode([4; 64])));
    assert_eq!(read(&named(PREFIX, &pairs)), Ok(Some(record(SseKind::Kms))));
    pairs.retain(|(name, _)| *name != KMS);
    let managed = read(&named(PREFIX, &pairs)).expect("read").expect("encrypted");
    assert_eq!((managed.kind, managed.key.sealed), (SseKind::Managed, [3; 64]));
}

/// Reads `stored` as `wanted`, and the record read is one a writer takes.
fn read_and_written_back(stored: &Entries, wanted: EncryptionRecord) {
    let found = read(stored).expect("read").expect("encrypted");
    assert_eq!(found, wanted);
    let written = transform().encryption_entries(&found).expect("written back");
    assert_eq!(read(&written), Ok(Some(wanted)));
}

#[test]
fn key_service_entries_of_a_client_key_record_are_ignored() {
    for stray in [vec![(KEY_ID, "my-key".to_string())], data_key_entries()] {
        let mut pairs = base(CUSTOMER);
        pairs.extend(stray);
        read_and_written_back(&named(PREFIX, &pairs), record(SseKind::Customer));
    }
}

#[test]
fn the_context_of_a_record_that_names_no_key_is_ignored() {
    for context in ["@".to_string(), STANDARD.encode(r#"{"a":"b"}"#)] {
        for (kind, name) in [(SseKind::Customer, CUSTOMER), (SseKind::Managed, MANAGED)] {
            let mut pairs = base(name);
            if kind == SseKind::Managed {
                pairs.extend(data_key_entries());
            }
            pairs.push((CONTEXT, context.clone()));
            read_and_written_back(&named(PREFIX, &pairs), record(kind));
        }
    }
}

#[test]
fn a_context_of_null_is_no_context() {
    let stored = changed(KMS, CONTEXT, Some(&STANDARD.encode("null")));
    read_and_written_back(&stored, record(SseKind::Kms));
}

#[test]
fn an_entry_of_encryption_without_a_sealed_key_is_damaged() {
    for name in [MULTIPART, IV, ALGORITHM, KEY_ID, DATA_KEY, CONTEXT] {
        let stored = named(PREFIX, &[(name, "x".to_string())]);
        assert_eq!(read(&stored), Err(TransformError::Damaged("no sealed key")), "{name}");
    }
}

#[test]
fn a_broken_entry_is_damaged() {
    let short = STANDARD.encode([1; 31]);
    let cases: [(&str, Option<&str>, &str); 9] = [
        (IV, None, "iv"),
        (IV, Some("@"), "iv"),
        (IV, Some(&short), "iv"),
        (ALGORITHM, None, "seal algorithm"),
        (KMS, Some(&short), "sealed key"),
        (KEY_ID, None, "data key"),
        (DATA_KEY, None, "data key"),
        (DATA_KEY, Some("@"), "data key"),
        (CONTEXT, Some("@"), "context"),
    ];
    for (name, value, what) in cases {
        let stored = changed(KMS, name, value);
        assert_eq!(read(&stored), Err(TransformError::Damaged(what)), "{name} {value:?}");
    }
}

#[test]
fn a_key_id_must_be_text_and_a_context_an_object_of_texts() {
    let mut stored = changed(KMS, KEY_ID, None);
    stored.push((format!("{PREFIX}{KEY_ID}").into_bytes(), vec![0xFF]));
    assert_eq!(read(&stored), Err(TransformError::Damaged("data key")));
    let list = STANDARD.encode("[1]");
    let stored = changed(KMS, CONTEXT, Some(&list));
    assert_eq!(read(&stored), Err(TransformError::Damaged("context")));
}

#[test]
fn an_unknown_seal_algorithm_is_unsupported() {
    let stored = changed(KMS, ALGORITHM, Some("ROT13"));
    assert_eq!(read(&stored), Err(TransformError::Unsupported("seal algorithm")));
}

#[test]
fn the_legacy_algorithm_is_read_for_a_client_key_only() {
    let stored = changed(CUSTOMER, ALGORITHM, Some("DARE-SHA256"));
    let found = read(&stored).expect("read").expect("encrypted");
    assert_eq!(found.kind, SseKind::Customer);
    assert_eq!(found.key.algorithm, SealAlgorithm::LegacyDareSha256);
    let stored = changed(MANAGED, ALGORITHM, Some("DARE-SHA256"));
    assert_eq!(read(&stored), Err(TransformError::Unsupported("legacy seal algorithm")));
}

#[test]
fn a_record_no_writer_makes_is_not_written() {
    let mut legacy = record(SseKind::Customer);
    legacy.key.algorithm = SealAlgorithm::LegacyDareSha256;
    let mut client_with_data_key = record(SseKind::Managed);
    client_with_data_key.kind = SseKind::Customer;
    let mut managed_without_data_key = record(SseKind::Managed);
    managed_without_data_key.data_key = None;
    let mut managed_with_context = record(SseKind::Managed);
    managed_with_context.context = Some(KmsContext::new());
    let cases = [
        (legacy, "legacy seal algorithm"),
        (client_with_data_key, "data key"),
        (managed_without_data_key, "data key"),
        (managed_with_context, "context"),
    ];
    for (given, what) in cases {
        let written = transform().encryption_entries(&given);
        assert_eq!(written, Err(TransformError::Invalid(what)));
    }
}
