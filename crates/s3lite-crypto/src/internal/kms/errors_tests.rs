//! The KMS error type: the sentinels every KMS answers with and the wrappers that add a cause.
use super::*;

#[test]
fn every_sentinel_carries_its_http_status_and_api_code() {
    for (error, code, api_code, message) in [
        (ERR_PERMISSION, 403, "kms:NotAuthorized", "insufficient permissions to perform KMS operation"),
        (ERR_KEY_EXISTS, 409, "kms:KeyAlreadyExists", "key with given key ID already exits"),
        (ERR_KEY_NOT_FOUND, 404, "kms:KeyNotFound", "key with given key ID does not exist"),
        (ERR_DECRYPT, 400, "kms:InvalidCiphertextException", "failed to decrypt ciphertext"),
        (ERR_NOT_SUPPORTED, 501, "kms:NotSupported", "requested functionality is not supported"),
    ] {
        assert_eq!((error.code, error.api_code, error.err, error.cause.as_ref()), (code, api_code, message, None), "the sentinel {api_code}");
        assert_eq!(error.error(), message, "a sentinel without a cause is its own message");
        assert_eq!(error.to_string(), message, "the Display of a sentinel is its message");
    }
}

#[test]
fn a_cause_is_appended_to_the_message() {
    let error = Error { code: 500, api_code: "kms:Something", err: "the operation failed", cause: Some("connection refused".to_string()) };
    assert_eq!(error.error(), "the operation failed: connection refused");
    assert_eq!(error.to_string(), "the operation failed: connection refused");
    assert_ne!(error, Error { code: 500, api_code: "kms:Something", err: "the operation failed", cause: None });
}

#[test]
fn the_three_failure_wrappers_answer_500_with_their_own_api_code() {
    let created = err_key_creation_failed("disk full");
    assert_eq!((created.code, created.api_code, created.err), (500, "kms:KeyCreationFailed", "failed to create KMS key"));
    assert_eq!(created.cause.as_deref(), Some("disk full"));

    let generated = err_key_generation_failed(std::io::Error::other("no entropy"));
    assert_eq!((generated.code, generated.api_code, generated.err), (500, "kms:KeyGenerationFailed", "failed to generate data key with KMS key"));
    assert_eq!(generated.error(), "failed to generate data key with KMS key: no entropy");

    let decrypted = err_decryption_failed(ERR_DECRYPT);
    assert_eq!((decrypted.code, decrypted.api_code, decrypted.err), (500, "kms:DecryptionFailed", "failed to decrypt ciphertext with KMS key"));
    assert_eq!(decrypted.cause.as_deref(), Some("failed to decrypt ciphertext"), "the cause is the Display of the wrapped error");
}

#[test]
fn an_error_matches_a_cause_of_its_chain_by_message() {
    let wrapped = anyhow::Error::new(ERR_KEY_NOT_FOUND).context("kms: while reading the object");
    assert!(error_matches(&wrapped, &ERR_KEY_NOT_FOUND), "the sentinel is somewhere in the chain");
    assert!(error_matches(&wrapped, &anyhow::Error::new(ERR_KEY_NOT_FOUND)), "another error with the same message matches");
    assert!(error_matches(&wrapped, &anyhow::anyhow!("kms: while reading the object")), "the context itself matches");
    assert!(!error_matches(&wrapped, &ERR_DECRYPT), "a different sentinel does not match");
    assert!(error_matches(&anyhow::Error::new(ERR_DECRYPT), &ERR_DECRYPT));
}