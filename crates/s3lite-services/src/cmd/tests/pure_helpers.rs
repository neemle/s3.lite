//! Small functions of the services that take plain inputs: the object errors the answers of a target convert to, the words
//! of the encoded user metadata headers, the checks of a request head, and the transports a configuration builds.
use crate::cmd::*;
use crate::cmd::mime_words::{B_ENCODING, Q_ENCODING};
use crate::internal::hash;
use crate::s3_client as s3c;

fn response(code: &str, status: i32) -> anyhow::Error {
    anyhow::Error::new(s3c::ErrorResponse { code: code.to_string(), status_code: status, ..Default::default() })
}

fn converted(code: &str) -> anyhow::Error {
    resp_to_object_error(&response(code, 400), &["bucket", "object", "version"]).unwrap_or_else(|| panic!("{code} converts"))
}

macro_rules! assert_converts_to {
    ($code:expr, $kind:ty) => {
        assert!(s3lite_errkit::find::<_, $kind>(&converted($code)).is_some(), "{} converts to {}", $code, stringify!($kind));
    };
}

#[test]
fn the_error_code_of_a_target_converts_to_the_object_layer_error_it_names() {
    assert_converts_to!("SlowDownWrite", InsufficientWriteQuorum);
    assert_converts_to!("SlowDownRead", InsufficientReadQuorum);
    assert_converts_to!("PreconditionFailed", PreConditionFailed);
    assert_converts_to!("InvalidRange", InvalidRange);
    assert_converts_to!("BucketAlreadyOwnedByYou", BucketAlreadyOwnedByYou);
    assert_converts_to!("BucketNotEmpty", BucketNotEmpty);
    assert_converts_to!("NoSuchBucketPolicy", BucketPolicyNotFound);
    assert_converts_to!("NoSuchLifecycleConfiguration", BucketLifecycleNotFound);
    assert_converts_to!("InvalidBucketName", BucketNameInvalid);
    assert_converts_to!("NoSuchBucket", BucketNotFound);
    assert_converts_to!("InvalidPart", InvalidPart);
    assert_converts_to!("XMinioInvalidObjectName", ObjectNameInvalid);
    assert_converts_to!("AccessDenied", PrefixAccessDenied);
    assert_converts_to!("XAmzContentSHA256Mismatch", hash::SHA256Mismatch);
    assert_converts_to!("NoSuchUpload", InvalidUploadID);
    assert_converts_to!("EntityTooSmall", PartTooSmall);
    assert_converts_to!("ReplicationPermissionCheck", ReplicationPermissionCheck);

    let version = converted("NoSuchVersion");
    assert_eq!(s3lite_errkit::find::<_, ObjectNotFound>(&version).expect("an object").version_id, "version", "a missing version names the version");
    let key = converted("NoSuchKey");
    let key = s3lite_errkit::find::<_, ObjectNotFound>(&key).expect("an object");
    assert_eq!((key.object.as_str(), key.version_id.as_str()), ("object", ""), "a missing key does not");
    let bucket_only = resp_to_object_error(&response("NoSuchKey", 404), &["bucket"]).expect("converted");
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&bucket_only).is_some(), "without an object the bucket is missing");
}

#[test]
fn an_answer_that_names_no_object_layer_error_is_kept_and_a_refused_method_and_a_down_target_are_converted() {
    assert!(resp_to_object_error(&response("SomethingElse", 400), &[]).is_none());
    assert!(resp_to_object_error(&anyhow::anyhow!("not an answer of a target"), &[]).is_none());
    assert!(resp_to_object_error(&response("MethodNotAllowed", 405), &["bucket", "object"]).is_some(), "a refused method is an object error");
    let down = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
    let converted = resp_to_object_error(&down, &[]).expect("a target that is down");
    assert!(s3lite_errkit::find::<_, BackendDown>(&converted).is_some());

    let kept = response("SomethingElse", 400);
    assert_eq!(object_err_view(&kept, &[]).to_string(), kept.to_string(), "the view of a kept error is the error");
    let missing_bucket = response("NoSuchBucket", 404);
    let view = object_err_view(&missing_bucket, &["bucket"]);
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&*view).is_some(), "the view of a converted error is the conversion");
}

#[test]
fn the_text_a_parse_of_an_id_fails_with_follows_its_length_and_prefix() {
    assert!(has_space_be(" a") && has_space_be("a ") && !has_space_be("a b"));
    for text in ["x".repeat(36), "x".repeat(38), "x".repeat(32)] {
        assert_eq!(go_uuid_parse_err(&text), "invalid UUID format");
    }
    assert_eq!(go_uuid_parse_err(&format!("URN:uuid:{}", "x".repeat(36))), "invalid UUID format");
    assert_eq!(go_uuid_parse_err(&"x".repeat(45)), "invalid urn prefix: \"xxxxxxxxx\"");
    assert_eq!(go_uuid_parse_err("short"), "invalid UUID length: 5");
    assert!(!is_max_object_size(GLOBAL_MAX_OBJECT_SIZE) && is_max_object_size(GLOBAL_MAX_OBJECT_SIZE + 1));
}

fn head_with(headers: &[(&str, &str)]) -> ReqHead {
    let mut map = ::http::HeaderMap::new();
    for (name, value) in headers {
        map.insert(::http::header::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    ReqHead::new(&::http::Method::PUT, &"/bucket/object".parse::<::http::Uri>().unwrap(), &map, "10.0.0.1:1234", false)
}

#[test]
fn a_request_has_a_content_checksum_when_its_md5_decodes_or_its_checksum_header_parses() {
    assert!(validate_length_and_checksum(&head_with(&[("content-md5", "1B2M2Y8AsgTpgAmY7PhCfg==")])));
    assert!(!validate_length_and_checksum(&head_with(&[("content-md5", "not base64!")])));
    assert!(validate_length_and_checksum(&head_with(&[("x-amz-checksum-crc32", "AAAAAA==")])));
    assert!(!validate_length_and_checksum(&head_with(&[("x-amz-checksum-crc32", "###")])), "a checksum that does not parse");
    assert!(!validate_length_and_checksum(&head_with(&[])), "no checksum at all");
}

#[test]
fn a_word_of_the_b_encoding_carries_the_base64_of_the_text_and_long_text_is_split_into_words() {
    assert_eq!(B_ENCODING.encode_value("UTF-8", "plain text"), "plain text", "plain ASCII is not encoded");
    assert_eq!(B_ENCODING.encode_value("UTF-8", "h\u{e9}llo"), "=?UTF-8?b?aMOpbGxv?=");

    let long = "\u{e9}".repeat(60);
    let words = B_ENCODING.encode_value("UTF-8", &long);
    let parts: Vec<&str> = words.split(' ').collect();
    assert!(parts.len() > 1, "a long text is split: {words}");
    assert!(parts.iter().all(|word| word.len() <= 75 && word.starts_with("=?UTF-8?b?") && word.ends_with("?=")), "{words}");
    use base64::Engine as _;
    let joined: Vec<u8> = parts.iter().flat_map(|word| base64::engine::general_purpose::STANDARD.decode(&word[10..word.len() - 2]).unwrap()).collect();
    assert_eq!(String::from_utf8(joined).unwrap(), long, "the words hold the whole text, no character is cut");

    let other = B_ENCODING.encode_value("ISO-8859-1", &"\u{e9}".repeat(60));
    assert!(!other.contains(' '), "a text of another charset is not split: {other}");
}

#[test]
fn a_word_of_the_q_encoding_spells_the_special_bytes_in_hex_and_long_text_is_split_into_words() {
    assert_eq!(Q_ENCODING.encode_value("UTF-8", "h\u{e9}llo w=?_"), "=?UTF-8?q?h=C3=A9llo_w=3D=3F=5F?=");
    let long = "\u{e9}".repeat(40);
    let words = Q_ENCODING.encode_value("UTF-8", &long);
    let parts: Vec<&str> = words.split(' ').collect();
    assert!(parts.len() > 1 && parts.iter().all(|word| word.len() <= 75), "{words}");
    let decoded: String = parts.iter().map(|word| word[10..word.len() - 2].to_string()).collect();
    assert_eq!(decoded, "=C3=A9".repeat(40));

    let other = Q_ENCODING.encode_value("ISO-8859-1", &"\u{e9}".repeat(40));
    assert!(!other.contains(' '), "a text of another charset is not split: {other}");
}

#[test]
fn bytes_that_are_not_utf8_are_encoded_one_by_one_and_the_escapes_of_a_go_string_are_undone() {
    assert_eq!(B_ENCODING.encode_bytes("UTF-8", &[0xff, 0xfe]), "=?UTF-8?b?//4=?=");
    assert_eq!(B_ENCODING.encode_bytes("UTF-8", b"ascii"), "ascii");
    // a character cut short, then a character the encoder must not split
    let words = B_ENCODING.encode_bytes("UTF-8", &[&[0xc3u8][..], "\u{e9}".repeat(60).as_bytes()].concat());
    assert!(words.contains(' '), "{words}");
    assert!(Q_ENCODING.encode_bytes("UTF-8", &[0xe2, 0x82]).starts_with("=?UTF-8?q?=E2=82"));

    // U+FDD0 U+F7FF stands for the byte 0xFF, a doubled U+FDD0 for a real one, a lone one for itself
    assert_eq!(B_ENCODING.encode_go_str("UTF-8", "\u{fdd0}\u{f7ff}"), B_ENCODING.encode_bytes("UTF-8", &[0xff]));
    assert_eq!(B_ENCODING.encode_go_str("UTF-8", "\u{fdd0}\u{fdd0}"), B_ENCODING.encode_value("UTF-8", "\u{fdd0}"));
    assert_eq!(B_ENCODING.encode_go_str("UTF-8", "\u{fdd0}a"), B_ENCODING.encode_value("UTF-8", "\u{fdd0}a"));
    assert_eq!(B_ENCODING.encode_go_str("UTF-8", "\u{fdd0}"), B_ENCODING.encode_value("UTF-8", "\u{fdd0}"));
}

#[test]
fn a_path_is_a_file_only_when_it_names_one() {
    let directory = std::env::temp_dir().join(format!("s3lite-is-file-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let file = directory.join("file");
    std::fs::write(&file, b"x").unwrap();
    assert!(is_file(file.to_str().unwrap()));
    assert!(!is_file(directory.to_str().unwrap()), "a directory is not a file");
    assert!(!is_file(directory.join("missing").to_str().unwrap()));
    std::fs::remove_dir_all(&directory).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_transports_of_a_configuration_are_built_with_or_without_a_client_certificate() {
    let app = AppState::new();
    let _internode = new_internode_http_transport(&app.rt, 4)();
    let _plain = new_http_transport_with_client_certs(&app.rt, "", "").await;
    let _half = new_http_transport_with_client_certs(&app.rt, "/no/such/cert.pem", "").await;
    let _unreadable = new_http_transport_with_client_certs(&app.rt, "/no/such/cert.pem", "/no/such/key.pem").await;
}

#[test]
fn the_resource_of_a_request_is_its_path_or_the_bucket_of_its_virtual_host_and_the_path() {
    let domains = vec!["example.com".to_string()];
    assert_eq!(get_resource("/key", "bucket.example.com:9000", &[]).unwrap(), "/key", "without domains the path is the resource");
    assert_eq!(get_resource("/key", "bucket.example.com:9000", &domains).unwrap(), "/bucket/key");
    assert_eq!(get_resource("/bucket/key", "example.com", &domains).unwrap(), "/bucket/key", "a host that is the domain itself names no bucket");
    assert_eq!(get_resource("/key", "other.org", &domains).unwrap(), "/key", "nor does a host of another domain");
    assert_eq!(get_resource("/key", &format!("{SYS_RESERVED_BUCKET}.example.com"), &domains).unwrap(), "/key", "the reserved bucket is not a virtual host");
    assert!(get_resource("/key", "bad host", &domains).is_err());
}

#[test]
fn an_error_is_ignored_when_it_is_one_of_the_listed_errors_and_an_answer_is_converted_or_kept() {
    let missing = anyhow::Error::new(BucketNotFound { bucket: "b".to_string(), ..Default::default() });
    assert!(is_err_ignored(&missing, &[&BucketNotFound { bucket: "b".to_string(), ..Default::default() }]));
    assert!(!is_err_ignored(&missing, &[&BucketNotFound { bucket: "other".to_string(), ..Default::default() }]));
    assert!(!is_err_ignored(&missing, &[]));

    assert_eq!(error_resp_to_object_error(anyhow::anyhow!("plain"), &[]).to_string(), "plain", "an error that is no answer of a target is kept");
    let converted = error_resp_to_object_error(response("NoSuchBucket", 404), &["bucket"]);
    assert!(s3lite_errkit::find::<_, BucketNotFound>(&converted).is_some());
}
