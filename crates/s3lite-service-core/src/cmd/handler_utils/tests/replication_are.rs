use crate::cmd::*;
use crate::internal::http as xhttp;
use crate::cmd::{extract_metadata_from_mime, extract_replication_metadata_from_mime, extract_req_params, extract_resp_elements, is_trusted_replication, trim_aws_chunked_content_encoding, with_replication_trust};
use std::collections::HashMap;
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use s3lite_auth::auth;
use http::HeaderMap;
use s3lite_ctx::Ctx;
use crate::cmd::handler_utils::tests::header_metadata::{wire_map, head};

#[test]
fn the_replication_headers_are_not_ordinary_metadata_but_are_restored_for_a_trusted_write() {
    let ctx = Ctx::background();
    let sealed = "X-S3lite-Replication-Server-Side-Encryption-Sealed-Key";
    let headers = wire_map(&[
        (sealed, &["sealed"]),
        ("X-S3lite-Replication-Actual-Object-Size", &["12"]),
        (REPLICATION_SSEC_CHECKSUM_HEADER.get(), &["crc", "more"]),
        ("Content-Type", &["text/plain"]),
        ("X-Amz-Meta-Colour", &["red"]),
    ]);
    // An ordinary write never takes them.
    let mut ordinary = HashMap::new();
    extract_metadata_from_mime(&ctx, Some(&headers), &mut ordinary).unwrap();
    assert_eq!(ordinary, HashMap::from([("content-type".to_string(), "text/plain".to_string()), ("X-Amz-Meta-Colour".to_string(), "red".to_string())]));
    // A trusted replication write restores them under the internal names, and only them.
    let mut restored = HashMap::new();
    extract_replication_metadata_from_mime(&ctx, Some(&headers), &mut restored).unwrap();
    let expected: HashMap<String, String> = [
        (format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-Sealed-Key"), "sealed".to_string()),
        (format!("{RESERVED_METADATA_PREFIX}Actual-Object-Size"), "12".to_string()),
        (REPLICATION_SSEC_CHECKSUM_HEADER.get().to_string(), "crc,more".to_string()),
    ]
    .into_iter()
    .collect();
    assert_eq!(restored, expected);
    // The spelling of the header names does not matter.
    let lower = wire_map(&[("x-s3lite-replication-encrypted-multipart", &["true"])]);
    let mut restored = HashMap::new();
    extract_replication_metadata_from_mime(&ctx, Some(&lower), &mut restored).unwrap();
    assert_eq!(restored, HashMap::from([(format!("{RESERVED_METADATA_PREFIX}Encrypted-Multipart"), "true".to_string())]));
}

#[test]
fn the_request_parameters_of_an_event_name_the_caller_the_site_and_the_source() {
    let ctx = Ctx::background();
    let mut cred = auth::Credentials::default();
    cred.access_key = "AKIAEXAMPLE".to_string();
    let request = head("/b/k", &[]);
    let params = extract_req_params(&cred, "eu-west-1".to_string(), &request, &ctx);
    assert_eq!(
        params,
        HashMap::from([
            ("region".to_string(), "eu-west-1".to_string()),
            ("principalId".to_string(), "AKIAEXAMPLE".to_string()),
            ("sourceIPAddress".to_string(), "10.1.2.3".to_string()),
        ])
    );
}

#[test]
fn the_principal_of_a_temporary_credential_is_its_parent_user() {
    let mut cred = auth::Credentials::default();
    cred.access_key = "TEMPKEY".to_string();
    cred.parent_user = "alice".to_string();
    let params = extract_req_params(&cred, String::new(), &head("/b/k", &[]), &Ctx::background());
    assert_eq!(params["principalId"], "alice");
    assert_eq!(params["region"], "");
}

#[test]
fn the_range_and_the_replication_marker_are_reported_when_they_are_there() {
    let cred = auth::Credentials::default();
    let request = head("/b/k", &[("Range", "bytes=0-9")]);
    let untrusted = Ctx::background();
    let params = extract_req_params(&cred, "r".to_string(), &request, &untrusted);
    assert_eq!(params["range"], "bytes=0-9");
    assert!(!params.contains_key(xhttp::SRV_SOURCE_REPLICATION_REQUEST.get()));
    let trusted = with_replication_trust(&untrusted, true, false);
    assert!(is_trusted_replication(&trusted));
    let params = extract_req_params(&cred, "r".to_string(), &request, &trusted);
    assert_eq!(params[xhttp::SRV_SOURCE_REPLICATION_REQUEST.get()], "");
    assert_eq!(params["principalId"], "");
}

#[test]
fn the_response_elements_of_an_event_are_the_ids_and_the_length() {
    let mut headers = HeaderMap::new();
    xhttp::hdr::set(&mut headers, xhttp::AMZ_REQUEST_ID, "req-1");
    xhttp::hdr::set(&mut headers, xhttp::AMZ_REQUEST_HOST_ID, "node-1");
    xhttp::hdr::set(&mut headers, xhttp::CONTENT_LENGTH, "42");
    xhttp::hdr::set(&mut headers, "X-Other", "left out");
    assert_eq!(
        extract_resp_elements(&headers),
        HashMap::from([("requestId".to_string(), "req-1".to_string()), ("nodeId".to_string(), "node-1".to_string()), ("content-length".to_string(), "42".to_string())])
    );
    let bare = extract_resp_elements(&HeaderMap::new());
    assert_eq!(bare.len(), 3);
    assert!(bare.values().all(String::is_empty));
}

#[test]
fn aws_chunked_is_removed_from_a_content_encoding_and_nothing_else() {
    for (encoding, trimmed) in [
        ("", ""),
        ("aws-chunked", ""),
        ("aws-chunked,gzip", "gzip"),
        ("gzip,aws-chunked", "gzip"),
        ("gzip,aws-chunked,br", "gzip,br"),
        ("gzip", "gzip"),
        ("gzip,br", "gzip,br"),
        ("AWS-chunked", ""),
        ("aws-chunked,aws-chunked", ""),
        ("aws-chunked, gzip", " gzip"),
    ] {
        assert_eq!(trim_aws_chunked_content_encoding(encoding), trimmed, "{encoding:?}");
    }
}

#[test]
fn metadata_of_a_streamed_upload_omits_chunked_encoding_after_optional_whitespace() {
    let ctx = Ctx::background();
    let headers = xhttp::hdr::WireMap::from([(xhttp::CONTENT_ENCODING.to_owned(), vec!["gzip, AWS-CHUNKED".to_owned()])]);
    let metadata = crate::cmd::extract_metadata(&ctx, &[&headers]);
    assert_eq!(metadata[&xhttp::CONTENT_ENCODING.to_lowercase()], "gzip");
}
