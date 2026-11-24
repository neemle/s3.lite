use super::*;
use base64::Engine;
use md5::Digest as _;

const OLD_KEY: [u8; 32] = [1; 32];
const NEW_KEY: [u8; 32] = [2; 32];

fn ssec_metadata(client_key: &[u8; 32]) -> HashMap<String, String> {
    let object_key = crypto::generate_key(client_key, None);
    let sealed = object_key.seal(client_key, crypto::generate_iv(None), &crypto::SSEC.string(), crypto::ObjectPath { bucket: "bucket", object: "key" });
    crypto::SSEC.create_metadata(None, &sealed)
}

fn rotation<'a>(old_key: &'a [u8; 32], new_key: &'a [u8; 32]) -> KeyRotation<'a> {
    KeyRotation { old_key, target_kind: None, new_key_id: "", new_key, bucket: "bucket", object: "key", crypto_ctx: kms::Context::default(), replace_context: false }
}

#[test]
fn byte_strings_are_equal_only_when_they_are_of_one_length_and_one_content() {
    assert!(constant_time_eq(b"abc", b"abc"));
    assert!(!constant_time_eq(b"abc", b"abd"));
    assert!(!constant_time_eq(b"abc", b"abcd"), "a longer string is no equal one");
}

#[test]
fn the_key_of_an_ssec_object_is_rotated_to_a_new_key_and_the_refusals_are_the_ones_of_aws() {
    let mut metadata = ssec_metadata(&OLD_KEY);
    let before = metadata.clone();

    // a wrong old key is access denied; the same wrong key twice is an invalid parameter
    let wrong = [9u8; 32];
    let denied = rotation(&wrong, &NEW_KEY).rotate_ssec(&mut metadata).unwrap_err();
    assert!(s3lite_errkit::has(&denied, &crypto::SseError::InvalidCustomerKey));
    let same_wrong = rotation(&wrong, &wrong).rotate_ssec(&mut metadata).unwrap_err();
    assert!(s3lite_errkit::has(&same_wrong, &EncryptionError::InvalidSSEParameters));
    assert_eq!(metadata, before, "a refused rotation changes nothing");

    // the same right key with the latest seal algorithm leaves the metadata as it is
    rotation(&OLD_KEY, &OLD_KEY).rotate_ssec(&mut metadata).unwrap();
    assert_eq!(metadata, before);
    // another key seals it again
    rotation(&OLD_KEY, &NEW_KEY).rotate_ssec(&mut metadata).unwrap();
    assert_ne!(metadata, before);
    rotation(&NEW_KEY, &OLD_KEY).rotate_ssec(&mut metadata).unwrap();
}

#[test]
fn the_headers_of_an_ssec_request_are_refused_beside_an_sse_s3_request_or_an_sse_s3_object_and_taken_alone() {
    let key = base64::engine::general_purpose::STANDARD.encode(OLD_KEY);
    let md5 = base64::engine::general_purpose::STANDARD.encode(md5::Md5::digest(OLD_KEY));
    let headers = |prefix: &str, extra: &[(&str, &str)]| {
        let mut map = ::http::HeaderMap::new();
        for (name, value) in [("algorithm", "AES256"), ("key", key.as_str()), ("key-MD5", md5.as_str())] {
            map.insert(::http::HeaderName::from_bytes(format!("{prefix}-customer-{name}").as_bytes()).unwrap(), value.parse().unwrap());
        }
        for (name, value) in extra {
            map.insert(::http::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
        }
        map
    };
    let ssec = "x-amz-server-side-encryption";
    let copy = "x-amz-copy-source-server-side-encryption";
    assert_eq!(parse_sse_customer_header(&headers(ssec, &[])).unwrap(), OLD_KEY.to_vec());
    assert!(s3lite_errkit::has(&parse_sse_customer_header(&headers(ssec, &[("x-amz-server-side-encryption", "AES256")])).unwrap_err(), &crypto::SseError::IncompatibleEncryptionMethod));
    assert!(parse_sse_customer_header(&::http::HeaderMap::new()).is_err());

    assert_eq!(parse_sse_copy_customer_request(&headers(copy, &[]), &HashMap::new()).unwrap(), OLD_KEY.to_vec());
    let s3_object = HashMap::from([(crypto::META_SEALED_KEY_S3.to_string(), "sealed".to_string())]);
    assert!(s3lite_errkit::has(&parse_sse_copy_customer_request(&headers(copy, &[]), &s3_object).unwrap_err(), &crypto::SseError::IncompatibleEncryptionMethod));
}
