//! The crypto error value and the fixed SSE error texts the S3 API returns.
use super::*;

#[test]
fn an_errorf_error_shows_its_message_and_has_no_cause() {
    let error = errorf("the object metadata was truncated".to_string());
    assert_eq!(error.to_string(), "the object metadata was truncated");
    assert!(std::error::Error::source(&error).is_none(), "errorf wraps nothing");
}

#[test]
fn an_errorf_w_error_keeps_the_cause_in_the_chain() {
    let cause = std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "unexpected eof");
    let error = errorf_w("reading the sealed key failed".to_string(), cause);
    assert_eq!(error.to_string(), "reading the sealed key failed", "the message is what the client sees");
    let source = std::error::Error::source(&error).expect("the wrapped cause");
    assert_eq!(source.to_string(), "unexpected eof");
}

#[test]
fn every_sse_error_carries_the_message_of_the_reference_server() {
    let cases = [
        (SseError::InvalidEncryptionMethod, "The encryption method is not supported"),
        (SseError::InvalidCustomerAlgorithm, "The SSE-C algorithm is not supported"),
        (SseError::MissingCustomerKey, "The SSE-C request is missing the customer key"),
        (SseError::MissingCustomerKeyMD5, "The SSE-C request is missing the customer key MD5"),
        (SseError::InvalidCustomerKey, "The SSE-C client key is invalid"),
        (SseError::SecretKeyMismatch, "The secret key does not match the secret key used during upload"),
        (SseError::CustomerKeyMD5Mismatch, "The provided SSE-C key MD5 does not match the computed MD5 of the SSE-C key"),
        (SseError::IncompatibleEncryptionMethod, "Server side encryption specified with both SSE-C and SSE-S3 headers"),
        (SseError::IncompatibleEncryptionWithCompression, "Server side encryption specified with SSE-C with compression not allowed"),
        (SseError::InvalidEncryptionKeyID, "KMS KeyID contains unsupported characters"),
        (SseError::MissingInternalIV, "The object metadata is missing the internal encryption IV"),
        (SseError::MissingInternalSealAlgorithm, "The object metadata is missing the internal seal algorithm"),
        (SseError::InvalidInternalIV, "The internal encryption IV is malformed"),
        (SseError::InvalidInternalSealAlgorithm, "The internal seal algorithm is invalid and not supported"),
        (SseError::OutOfEntropy, "Unable to read enough randomness from the system"),
    ];
    assert_eq!(cases.len(), 15, "every error of the reference package is listed");
    for (error, message) in cases {
        assert_eq!(error.to_string(), message, "{error:?}");
    }
}