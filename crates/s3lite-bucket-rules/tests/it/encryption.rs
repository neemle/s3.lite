//! Bucket default encryption: `ServerSideEncryptionConfiguration` documents and applying them to PUT headers.
use super::common::s3_doc;
use anyhow::anyhow;
use s3lite_bucket_rules::internal::bucket::encryption::{ApplyOptions, BucketSSEConfig, parse_bucket_sse_config};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use http::{HeaderMap, HeaderName, HeaderValue};

fn rule(algo: &str, key: &str) -> String {
    let key = if key.is_empty() { String::new() } else { format!("<KMSMasterKeyID>{key}</KMSMasterKeyID>") };
    format!(
        "<Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>{algo}</SSEAlgorithm>{key}         </ApplyServerSideEncryptionByDefault></Rule>"
    )
}

fn parse(body: &str) -> anyhow::Result<BucketSSEConfig> {
    parse_bucket_sse_config(s3_doc("ServerSideEncryptionConfiguration", body).as_bytes())
}

#[test]
fn aes256_and_kms_documents_parse() {
    let aes = parse(&rule("AES256", "")).unwrap();
    assert_eq!((aes.algo().string(), aes.key_id().as_str()), ("AES256", ""));
    assert_eq!(aes.xmlns, "http://s3.amazonaws.com/doc/2006-03-01/");
    let kms = parse(&rule("aws:kms", "arn:aws:kms:us-east-1:111122223333:key/my-key")).unwrap();
    assert_eq!(kms.algo().string(), "aws:kms");
    assert_eq!(
        kms.key_id(),
        "us-east-1:111122223333:key/my-key",
        "the `arn:aws:kms:` prefix is cut, the rest is the key id"
    );
}

#[test]
fn the_key_id_drops_the_server_arn_prefix() {
    let config = parse(&rule("aws:kms", "arn:aws:kms:my-key")).unwrap();
    assert_eq!(config.key_id(), "my-key");
}

#[test]
fn invalid_documents_are_refused() {
    let cases = [
        ("two rules", format!("{}{}", rule("AES256", ""), rule("AES256", "")), "only one"),
        ("no rule", String::new(), "only one"),
        ("unknown algorithm", rule("DES", ""), "Unknown SSE algorithm"),
        ("key with AES256", rule("AES256", "k"), "aws:kms only"),
        ("kms without key", rule("aws:kms", ""), "missing"),
    ];
    for (name, body, needle) in cases {
        let error = parse(&body).expect_err(name);
        assert!(error.to_string().contains(needle), "{name}: {error}");
    }
}

#[test]
fn serialization_keeps_the_on_disk_root_element() {
    let config = parse(&rule("aws:kms", "k1")).unwrap();
    let xml = quick_xml::se::to_string(&config).unwrap();
    assert!(xml.starts_with("<ServerSideEncryptionConfiguration"), "{xml}");
    assert!(
        xml.contains("<SSEAlgorithm>aws:kms</SSEAlgorithm>") && xml.contains("<KMSMasterKeyID>k1</KMSMasterKeyID>"),
        "{xml}"
    );
    assert_eq!(parse_bucket_sse_config(xml.as_bytes()).unwrap().key_id(), "k1");
}

/// The first value of a header, "" when it is absent.
fn get<'a>(headers: &'a HeaderMap, key: &str) -> &'a str {
    headers.get(key).map_or("", |value| value.to_str().unwrap())
}

fn apply(config: Option<&BucketSSEConfig>, headers: &[(&str, &str)], auto: bool) -> HeaderMap {
    let mut header_map = HeaderMap::new();
    for (k, value) in headers {
        header_map.insert(HeaderName::from_bytes(k.as_bytes()).unwrap(), HeaderValue::from_str(value).unwrap());
    }
    BucketSSEConfig::apply(config, &mut header_map, ApplyOptions { auto_encrypt: auto });
    header_map
}

#[test]
fn apply_sets_the_default_headers_unless_the_request_asks_for_encryption() {
    let aes = parse(&rule("AES256", "")).unwrap();
    assert_eq!(get(&apply(Some(&aes), &[], false), "X-Amz-Server-Side-Encryption"), "AES256");
    let kms = parse(&rule("aws:kms", "k1")).unwrap();
    let header_map = apply(Some(&kms), &[], false);
    assert_eq!(get(&header_map, "X-Amz-Server-Side-Encryption"), "aws:kms");
    assert_eq!(get(&header_map, "X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id"), "k1");
    let own = apply(Some(&kms), &[("X-Amz-Server-Side-Encryption", "AES256")], false);
    assert_eq!(get(&own, "X-Amz-Server-Side-Encryption"), "AES256", "an explicit request header is never overwritten");
    assert_eq!(get(&own, "X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id"), "");
}

#[test]
fn without_a_bucket_config_only_auto_encryption_adds_sse_kms() {
    assert_eq!(get(&apply(None, &[], false), "X-Amz-Server-Side-Encryption"), "");
    let header_map = apply(None, &[], true);
    assert_eq!(get(&header_map, "X-Amz-Server-Side-Encryption"), "aws:kms");
    assert_eq!(get(&header_map, "X-Amz-Server-Side-Encryption-Aws-Kms-Key-Id"), "", "the server's default key is used");
}
