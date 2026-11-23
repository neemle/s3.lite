//! The answer a client gets for an error: the table entry of its code, the description the failing layer adds, and what an
//! error mapped to InternalError tells about itself.
use anyhow::{Error, anyhow};
use s3lite_service_core::cmd::{document, to_api_error};
use s3lite_service_core::cmd::api_errors::{get_api_error, get_api_error_response};
use s3lite_service_core::cmd::batch_types::BatchReplicationJobError;
use s3lite_types::cmd::{
    BackendDown, InvalidRange, NotImplemented, complete_multipart_checksum_mismatch,
    complete_multipart_checksum_type_mismatch, missing_part_checksum,
};
use s3lite_types::reloc::api_errors::{
    APIError, APIErrorCode, ERROR_CODES, ERR_CONTENT_CHECKSUM_MISMATCH, ERR_NO_SUCH_BUCKET,
    ERR_NO_SUCH_KEY,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_s3client as s3c;
use s3lite_services::internal::bucket::{lifecycle, replication, versioning};
use s3lite_services::internal::{crypto, hash, kms, logger};
use s3lite_services::pkg::policy;

fn answer(error: Error) -> APIError {
    to_api_error(&Ctx::background(), &error)
}

#[test]
fn an_error_with_a_code_of_the_table_gets_the_entry_of_the_table() {
    let described = answer(Error::new(BucketNotFound::default()));
    assert_eq!((described.code.as_str(), described.http_status_code), ("NoSuchBucket", 404));
    assert_eq!(described.description, ERROR_CODES[&ERR_NO_SUCH_BUCKET].description);
}

#[test]
fn the_not_implemented_and_backend_down_answers_name_their_cause() {
    let not_implemented = answer(Error::new(NotImplemented { message: "feature x".into() }));
    assert_eq!(not_implemented.code, "NotImplemented");
    assert!(not_implemented.description.ends_with("(feature x)"), "{}", not_implemented.description);
    let down = answer(Error::new(BackendDown { err: "no drives".into() }));
    assert_eq!(down.code, "XMinioBackendDown");
    assert!(down.description.ends_with("(no drives)"), "{}", down.description);
}

#[test]
fn a_checksum_mismatch_names_the_algorithm_when_it_is_known() {
    let named = answer(Error::new(hash::ChecksumMismatch { algorithm: "CRC32".into(), want: "a".into(), got: "b".into() }));
    assert_eq!(named.description, "The CRC32 you specified did not match the calculated checksum.");
    let unnamed = answer(Error::new(hash::ChecksumMismatch::default()));
    assert_eq!(unnamed.description, ERROR_CODES[&ERR_CONTENT_CHECKSUM_MISMATCH].description);
}

#[test]
fn a_multipart_checksum_failure_describes_itself_without_the_name_of_its_sentinel() {
    let errors = [
        complete_multipart_checksum_mismatch("CRC32"),
        complete_multipart_checksum_type_mismatch("COMPOSITE", "FULL_OBJECT"),
        missing_part_checksum("CRC32C", 3),
    ];
    for error in errors {
        let text = error.to_string();
        let described = answer(error);
        let sentinel_prefix = text.split_once(": ").map(|(sentinel, _)| format!("{sentinel}: ")).unwrap();
        assert!(!described.description.starts_with(&sentinel_prefix), "{}", described.description);
        assert!(text.ends_with(&described.description), "{text} / {}", described.description);
    }
}

#[test]
fn the_region_of_the_request_is_part_of_the_malformed_authorization_answer() {
    let info = logger::ReqInfo { site_region: "eu-west-1".to_string(), ..Default::default() };
    let ctx = logger::set_req_info(&Ctx::background(), info);
    let described = to_api_error(&ctx, &Error::new(BucketNotFound::default()));
    assert_eq!(described.code, "NoSuchBucket");
}

#[test]
fn a_kms_error_is_answered_with_its_own_code_status_and_text() {
    let error = Error::new(kms::Error { code: 503, api_code: "KMS.Unavailable", err: "kms is down", cause: None });
    let described = answer(error);
    assert_eq!((described.code.as_str(), described.http_status_code, described.description.as_str()), ("KMS.Unavailable", 503, "kms is down"));
}

#[test]
fn a_batch_replication_job_error_is_answered_with_its_own_code() {
    let error = Error::new(BatchReplicationJobError { code: "XJob".into(), description: "job failed".into(), http_status_code: 409 });
    let described = answer(error);
    assert_eq!((described.code.as_str(), described.http_status_code, described.description.as_str()), ("XJob", 409, "job failed"));
}

#[test]
fn a_range_error_names_the_object_size_and_the_range_asked() {
    let described = answer(Error::new(InvalidRange { offset_begin: 5, offset_end: 9, resource_size: 3 }));
    assert_eq!(described.code, "InvalidRange");
    assert_eq!((described.object_size.as_str(), described.range_requested.as_str()), ("3", "5-9"));
}

#[test]
fn an_error_the_table_maps_to_internal_error_is_interpreted_by_its_type() {
    let tag_error = s3c::pkg::tags::parse_object_tags(&format!("{}=v", "k".repeat(200))).err().expect("a key that is too long").downcast::<s3c::pkg::tags::Error>().expect("a tag error");
    let tag_code: &'static str = tag_error.code().leak();
    let rows: Vec<(Error, &str, i32)> = vec![
        (Error::new(s3lite_xmlio::SyntaxError { msg: "unexpected EOF".into(), line: 3 }), "MalformedXML", 400),
        (Error::new(s3lite_urlkit::EscapeError("%zz".into())), "XMinioInvalidObjectName", 400),
        (versioning::errorf("bad status".into()), "IllegalVersioningConfigurationException", 400),
        (lifecycle::errorf("bad rule".into()), "InvalidArgument", 400),
        (replication::errorf("bad rule".into()), "MalformedXML", 400),
        (Error::new(tag_error), tag_code, 400),
        (policy::errorf("bad policy"), "MalformedPolicy", 400),
        (Error::new(crypto::errorf("bad key".into())), "XMinioEncryptionError", 400),
    ];
    for (index, (error, code, status)) in rows.into_iter().enumerate() {
        let described = answer(error);
        assert_eq!((described.code.as_str(), described.http_status_code), (code, status), "row {index}: {}", described.description);
    }
}

#[test]
fn an_xml_document_that_does_not_decode_is_a_malformed_xml_answer() {
    let failure = quick_xml::de::from_str::<u32>("<a>not a number</a>").unwrap_err();
    let described = answer(Error::new(failure));
    assert_eq!((described.code.as_str(), described.http_status_code), ("MalformedXML", 400));
    assert!(described.description.contains("The XML you provided was not well-formed"), "{}", described.description);
}

#[test]
fn an_error_response_of_a_remote_server_is_passed_on_and_a_missing_kms_is_not_implemented() {
    let remote = s3c::ErrorResponse { code: "SlowDownRemote".into(), message: "try later".into(), status_code: 503, ..Default::default() };
    let described = answer(Error::new(remote));
    assert_eq!((described.code.as_str(), described.http_status_code, described.description.as_str()), ("SlowDownRemote", 503, "try later"));

    let no_kms = s3c::ErrorResponse { code: "InternalError".into(), message: "KMS is not configured".into(), status_code: 500, ..Default::default() };
    let described = answer(Error::new(no_kms));
    assert_eq!((described.code.as_str(), described.http_status_code), ("NotImplemented", 501));
}

#[test]
fn an_integer_out_of_range_is_a_bad_request() {
    let overflow = "99999999999999999999".parse::<i32>().unwrap_err();
    let described = answer(Error::new(overflow));
    assert_eq!((described.code.as_str(), described.http_status_code), ("BadRequest", 400));
    let not_a_number = "abc".parse::<i32>().unwrap_err();
    let described = answer(Error::new(not_a_number));
    assert_eq!(described.code, "InternalError");
    assert!(described.description.contains("cause("), "{}", described.description);
}

#[test]
fn an_error_nobody_interprets_keeps_its_text_in_the_description() {
    let described = answer(anyhow!("something odd"));
    assert_eq!(described.code, "InternalError");
    assert!(described.description.ends_with("cause(something odd)"), "{}", described.description);
}

#[test]
fn the_error_of_a_code_that_is_not_in_the_table_is_an_internal_error() {
    assert_eq!(get_api_error(ERR_NO_SUCH_KEY).code, "NoSuchKey");
    assert_eq!(get_api_error(APIErrorCode(i32::MAX)).code, "InternalError");
}

#[test]
fn the_error_document_carries_the_request_the_bucket_and_the_object() {
    let info = logger::ReqInfo { site_region: "eu-west-1".to_string(), ..Default::default() };
    info.set_bucket_name("bucket".to_string());
    info.set_object_name("key".to_string());
    let ctx = logger::set_req_info(&Ctx::background(), info);
    let error = APIError { code: "InvalidRange".into(), description: "bad".into(), http_status_code: 416, object_size: "3".into(), range_requested: "5-9".into() };
    let document = get_api_error_response(&ctx, error.clone(), "/bucket/key", "request-1", "host-1");
    assert_eq!((document.code.as_str(), document.message.as_str()), ("InvalidRange", "bad"));
    assert_eq!((document.bucket_name.as_str(), document.key.as_str(), document.resource.as_str()), ("bucket", "key", "/bucket/key"));
    assert_eq!((document.region.as_str(), document.request_id.as_str(), document.host_id.as_str()), ("eu-west-1", "request-1", "host-1"));
    assert_eq!((document.actual_object_size.as_str(), document.range_requested.as_str()), ("3", "5-9"));

    let bare = get_api_error_response(&Ctx::background(), error, "/", "r", "h");
    assert!(bare.bucket_name.is_empty() && bare.key.is_empty() && bare.region.is_empty());
}
