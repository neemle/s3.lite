use super::*;
use s3lite_types::cmd::complete_multipart_checksum_mismatch;

fn reply(error: impl Into<Error>) -> APIError {
    to_api_error(&Ctx::background(), error.into())
}

#[test]
fn an_unsatisfiable_byte_range_carries_the_requested_range_and_object_size() {
    let response = reply(InvalidRange {
        offset_begin: 8,
        offset_end: 12,
        resource_size: 5,
    });
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("InvalidRange", 416)
    );
    assert_eq!(response.object_size, "5");
    assert_eq!(response.range_requested, "8-12");
}

#[test]
fn malformed_xml_and_bad_url_escapes_are_client_errors() {
    let xml_error = quick_xml::de::from_str::<versioning::Versioning>(
        "<VersioningConfiguration><Status>Enabled</VersioningConfiguration>",
    )
    .unwrap_err();
    let response = reply(xml_error);
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("MalformedXML", 400)
    );
    assert!(response.description.contains("Status"));

    let escape_error = s3lite_urlkit::query_unescape("%z5").unwrap_err();
    let response = reply(escape_error);
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("XS3liteInvalidObjectName", 400)
    );
    assert!(response.description.contains("%z5"));
}

#[test]
fn integer_overflow_in_a_request_parameter_preserves_the_parse_diagnostic() {
    let overflow = "2147483648".parse::<i32>().unwrap_err();
    let description = overflow.to_string();
    let response = reply(overflow);
    assert_eq!((response.code.as_str(), response.http_status_code), ("BadRequest", 400));
    assert_eq!(response.description, description);
}

#[test]
fn remote_errors_keep_the_peers_diagnostic_and_an_unavailable_kms_is_not_implemented() {
    let response = reply(s3c::ErrorResponse {
        status_code: 403,
        code: "AccessDenied".into(),
        message: "The replication role is not allowed to read this object".into(),
        ..Default::default()
    });
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("AccessDenied", 403)
    );
    assert_eq!(
        response.description,
        "The replication role is not allowed to read this object"
    );

    let response = reply(s3c::ErrorResponse {
        status_code: 400,
        code: "InvalidRequest".into(),
        message: "KMS is not configured at the peer".into(),
        ..Default::default()
    });
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("NotImplemented", 501)
    );
    assert_eq!(response.description, "KMS is not configured at the peer");
}

#[test]
fn an_object_tagging_request_reports_its_duplicate_key() {
    let duplicate = tags::parse_object_tags("owner=backup&owner=archive").unwrap_err();
    let response = reply(duplicate);
    assert_eq!((response.code.as_str(), response.http_status_code), ("InvalidTag", 400));
    assert_eq!(response.description, "Cannot provide multiple Tags with the same key");
}

#[test]
fn a_kms_denial_keeps_its_s3_error_code_and_status() {
    let response = reply(kms::ERR_PERMISSION);
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("kms:NotAuthorized", 403)
    );
    assert_eq!(
        response.description,
        "insufficient permissions to perform KMS operation"
    );
}

#[test]
fn an_invalid_iam_policy_explains_why_the_requested_write_was_rejected() {
    let invalid_policy = br#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":[],"Resource":["arn:aws:s3:::records/*"]}]}"#;
    let error = policy::parse_config_strict(invalid_policy.as_slice()).unwrap_err();
    let expected = error.to_string();
    let response = reply(error);
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("MalformedPolicy", 400)
    );
    assert_eq!(response.description, expected);
}

#[test]
fn unsupported_bucket_versioning_and_empty_replication_rules_keep_their_client_errors() {
    let mut xml = b"<VersioningConfiguration><Status>Disabled</Status></VersioningConfiguration>".as_slice();
    let error = versioning::parse_config(&mut xml).unwrap_err();
    let response = reply(error);
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("IllegalVersioningConfigurationException", 400)
    );
    assert!(response.description.contains("unsupported Versioning status Disabled"));

    let error = replication::Config::default()
        .ensure_valid("records", false)
        .unwrap_err();
    let description = error.to_string();
    let response = reply(error);
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("MalformedXML", 400)
    );
    assert_eq!(response.description, description);
}

#[test]
fn missing_batch_source_buckets_and_empty_lifecycle_rules_keep_their_diagnostics() {
    use s3lite_bucket_rules::internal::bucket::object::lock::Retention;

    let missing = BatchReplicationJobError::new(
        "NoSuchSourceBucket",
        "The specified bucket records does not exist".into(),
        ::http::StatusCode::NOT_FOUND,
    );
    let response = reply(missing);
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("NoSuchSourceBucket", 404)
    );
    assert_eq!(response.description, "The specified bucket records does not exist");

    let invalid = lifecycle::Lifecycle::default()
        .ensure_valid(&Retention::default())
        .unwrap_err();
    let reason = invalid.to_string();
    let response = reply(invalid);
    assert_eq!(
        (response.code.as_str(), response.http_status_code),
        ("InvalidArgument", 400)
    );
    assert_eq!(response.description, reason);
}

#[test]
fn checksum_responses_name_the_algorithm_for_streaming_and_multipart_writes() {
    let streamed = reply(hash::ChecksumMismatch {
        algorithm: "CRC32C".into(),
        want: "AAAAAA==".into(),
        got: "AQAAAA==".into(),
    });
    assert_eq!(streamed.http_status_code, 400);
    assert_eq!(
        streamed.description,
        "The CRC32C you specified did not match the calculated checksum."
    );

    let completed = reply(complete_multipart_checksum_mismatch("CRC32C"));
    assert_eq!(
        (completed.code.as_str(), completed.http_status_code),
        ("BadDigest", 400)
    );
    assert_eq!(
        completed.description,
        "The CRC32C you specified did not match the calculated checksum."
    );
}

#[test]
fn checksum_mismatches_without_an_algorithm_use_the_standard_s3_description() {
    let response = reply(hash::ChecksumMismatch {
        want: "AAAAAA==".into(),
        got: "AQAAAA==".into(),
        ..Default::default()
    });
    assert_eq!((response.code.as_str(), response.http_status_code), ("XAmzContentChecksumMismatch", 400));
    assert_eq!(response.description, "The provided 'x-amz-checksum' header does not match what was computed.");
}

#[test]
fn a_truncated_bucket_xml_document_reports_the_parser_diagnostic() {
    let error = xml::decode_first::<versioning::Versioning>(b"<VersioningConfiguration><Status>Enabled</Status>")
        .unwrap_err();
    let reason = error.to_string();
    let response = reply(error);
    assert_eq!((response.code.as_str(), response.http_status_code), ("MalformedXML", 400));
    assert!(response.description.ends_with(&format!("({reason})")));
}

#[test]
fn unsupported_and_unavailable_operations_keep_the_backend_diagnostic() {
    use base64::Engine;
    use crate::cmd::check_list_multipart_args;
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
    use s3lite_types::cmd::BackendDown;

    let upload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("legacy-upload-id");
    let unsupported = check_list_multipart_args(&SysDirs::standard(), "records", "", "backup/", &upload).unwrap_err();
    let reason = unsupported.to_string();
    let response = reply(unsupported);
    assert_eq!((response.code.as_str(), response.http_status_code), ("NotImplemented", 501));
    assert!(response.description.ends_with(&format!("({reason})")));

    let unavailable = reply(BackendDown { err: "replication target refused the connection".into() });
    assert_eq!((unavailable.code.as_str(), unavailable.http_status_code), ("XS3liteBackendDown", 400));
    assert!(unavailable.description.ends_with("(replication target refused the connection)"));
}

#[test]
fn a_listing_marker_that_is_base64_but_not_a_native_upload_id_returns_invalid_argument() {
    use base64::Engine;
    use crate::cmd::check_list_multipart_args;
    use s3lite_kernel::domain::kernel::sysdirs::SysDirs;

    let upload = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("legacy-upload-id");
    let invalid = check_list_multipart_args(&SysDirs::standard(), "records", "", "backup.tar", &upload).unwrap_err();
    let response = reply(invalid);
    assert_eq!((response.code.as_str(), response.http_status_code), ("InvalidArgument", 400));
    assert!(response.description.contains("upload-id-marker must contain a native multipart upload ID"));
}

#[test]
fn a_saturated_node_uses_the_busy_api_error_in_its_health_response() {
    use crate::cmd::get_api_error;
    use s3lite_types::reloc::api_errors::ERR_BUSY;

    let busy = get_api_error(ERR_BUSY);
    assert_eq!(busy.http_status_code, 503);
    assert_eq!(busy.code, "ServerBusy");
    assert!(!busy.description.is_empty());
}

#[test]
fn an_unreadable_customer_seal_reports_an_encryption_error() {
    use crypto::Type;
    let key = crypto::ObjectKey([9; 32]);
    let sealed = key.seal(&[4; 32], [2; 32], &crypto::SSEC.string(), crypto::ObjectPath { bucket: "records", object: "archive" });
    let mut metadata = crypto::SSEC.create_metadata(None, &sealed);
    metadata.remove(crypto::META_SEALED_KEY_SSEC);
    let error = crypto::SSEC.parse_metadata(&metadata).err().unwrap();

    let response = reply(error);
    assert_eq!((response.code.as_str(), response.http_status_code), ("XS3liteEncryptionError", 400));
    assert_eq!(response.description, "The object metadata is missing the internal sealed key for SSE-C");
}
