use super::*;
use crate::internal::http as xhttp;
use ::http::HeaderMap;
use std::io::{self, Read};

fn sse_rule(algorithm: &str, key_id: &str) -> String {
    format!(
        "<Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>{algorithm}</SSEAlgorithm>{key_id}</ApplyServerSideEncryptionByDefault></Rule>"
    )
}

fn document(rules: &str, namespace: &str) -> String {
    format!("<ServerSideEncryptionConfiguration{namespace}>{rules}</ServerSideEncryptionConfiguration>")
}

fn parse(xml: &str) -> anyhow::Result<BucketSSEConfig> {
    parse_bucket_sse_config(&mut xml.as_bytes() as &mut dyn Read)
}

#[test]
fn parsed_encryption_defaults_fill_only_missing_request_headers() {
    let aes = parse(&document(&sse_rule(AES256, ""), "")).unwrap();
    assert_eq!(aes.algo(), AES256);
    assert_eq!(aes.algo().string(), AES256);
    assert!(aes.key_id().is_empty());
    assert_eq!(aes.xmlns, XML_NS);
    let mut headers = HeaderMap::new();
    BucketSSEConfig::apply(Some(&aes), &mut headers, ApplyOptions::default());
    assert_eq!(headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], AES256);
    assert!(!headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID));

    let kms = parse(&document(
        &sse_rule(AWS_KMS, "<KMSMasterKeyID>arn:aws:kms:archive-key</KMSMasterKeyID>"),
        " xmlns=\"urn:s3:bucket\"",
    ))
    .unwrap();
    assert_eq!(kms.xmlns, "urn:s3:bucket");
    assert_eq!(kms.key_id(), "archive-key");
    BucketSSEConfig::apply(Some(&kms), &mut headers, ApplyOptions { auto_encrypt: true });
    assert_eq!(headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], AES256);
    headers.clear();
    BucketSSEConfig::apply(Some(&kms), &mut headers, ApplyOptions::default());
    assert_eq!(headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], AWS_KMS);
    assert_eq!(headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID], "archive-key");
    let encoded = quick_xml::se::to_string(&kms).unwrap();
    assert!(encoded.starts_with("<ServerSideEncryptionConfiguration"));
    assert_eq!(parse(&encoded).unwrap().key_id(), "archive-key");

    headers.clear();
    BucketSSEConfig::apply(None, &mut headers, ApplyOptions::default());
    assert!(headers.is_empty());
    let empty = BucketSSEConfig::default();
    assert!(empty.key_id().is_empty() && empty.algo().string().is_empty());
    BucketSSEConfig::apply(Some(&empty), &mut headers, ApplyOptions::default());
    assert!(headers.is_empty());
    BucketSSEConfig::apply(None, &mut headers, ApplyOptions { auto_encrypt: true });
    assert_eq!(headers[xhttp::AMZ_SERVER_SIDE_ENCRYPTION], AWS_KMS);
    assert!(!headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID));
}

#[test]
fn encryption_xml_validates_the_algorithm_rule_count_and_key_identifier() {
    for (rules, error) in [
        (String::new(), "only one server-side encryption rule"),
        (sse_rule(AES256, "").repeat(2), "only one server-side encryption rule"),
        (sse_rule("AES128", ""), "Unknown SSE algorithm"),
        (
            sse_rule(AES256, "<KMSMasterKeyID>archive-key</KMSMasterKeyID>"),
            "MasterKeyID is allowed with aws:kms only",
        ),
        (sse_rule(AWS_KMS, ""), "MasterKeyID is missing with aws:kms"),
        (
            sse_rule(AWS_KMS, "<KMSMasterKeyID> archive-key</KMSMasterKeyID>"),
            "MasterKeyID contains unsupported characters",
        ),
        (
            sse_rule(AWS_KMS, "<KMSMasterKeyID>archive-key </KMSMasterKeyID>"),
            "MasterKeyID contains unsupported characters",
        ),
    ] {
        let actual = parse(&document(&rules, "")).unwrap_err().to_string();
        assert!(actual.contains(error), "{actual}");
    }
    let absent = parse(&document("<Rule/>", "")).unwrap();
    assert!(absent.algo().string().is_empty());
    assert!(!quick_xml::se::to_string(&absent).unwrap().contains("SSEAlgorithm"));
    assert!(parse("<ServerSideEncryptionConfiguration><Rule>").is_err());
}

#[test]
fn default_encryption_propagates_reader_errors_and_never_inserts_invalid_headers() {
    struct Unreadable;
    impl Read for Unreadable {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::other("encryption document unavailable"))
        }
    }
    assert_eq!(
        parse_bucket_sse_config(&mut Unreadable as &mut dyn Read)
            .unwrap_err()
            .to_string(),
        "encryption document unavailable"
    );
    let config = parse(&document(
        &sse_rule(AWS_KMS, "<KMSMasterKeyID>archive&#10;key</KMSMasterKeyID>"),
        "",
    ))
    .unwrap();
    let mut headers = HeaderMap::new();
    BucketSSEConfig::apply(Some(&config), &mut headers, ApplyOptions::default());
    assert!(!headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID));
}

#[test]
fn encryption_algorithm_serialization_requires_a_supported_string() {
    for value in [AES256, AWS_KMS] {
        let text = serde_json::to_string(value).unwrap();
        let algorithm: Algorithm = serde_json::from_str(&text).unwrap();
        assert_eq!(algorithm, value);
        assert_eq!(serde_json::to_string(&algorithm).unwrap(), text);
    }
    assert!(serde_json::from_str::<Algorithm>(r#""unknown""#).is_err());
    assert!(serde_json::from_str::<Algorithm>("12").is_err());
}
