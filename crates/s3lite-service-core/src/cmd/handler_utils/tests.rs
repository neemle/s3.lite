//! What the handlers read of a request before they act on it: the copy and tagging directives, the user metadata a request
//! carries, the effective value of a field that may sit in a header or in the query, and the parameters and elements an event
//! notification reports.
use crate::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_bucket_types::bucket_meta_ports::BucketMetadataStore;
use s3lite_types::cmd::EndpointsListExt;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::cmd::AppState;
use anyhow::Error;
use std::collections::HashMap;
use std::collections::HashSet;
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use crate::cmd::REPLICATION_TO_INTERNAL_HEADERS;
use crate::cmd::ReqHead;
use s3lite_types::domain::types::RequestError;
use crate::cmd::SUPPORTED_HEADERS;
use crate::cmd::VALID_SSE_REPLICATION_HEADERS;
use crate::cmd::extract_metadata;
use crate::cmd::extract_metadata_from_mime;
use crate::cmd::extract_metadata_from_req;
use crate::cmd::extract_replication_metadata_from_mime;
use crate::cmd::extract_req_params;
use crate::cmd::extract_resp_elements;
use crate::cmd::get_request_header_or_query_value;
use crate::cmd::get_request_values;
use crate::cmd::is_directive_copy;
use crate::cmd::is_directive_replace;
use crate::cmd::is_directive_valid;
use crate::cmd::is_trusted_replication;
use crate::cmd::is_valid_location;
use crate::cmd::trim_aws_chunked_content_encoding;
use crate::cmd::with_replication_trust;
use s3lite_auth::auth;
use crate::internal::http as xhttp;
use ::http::{HeaderMap, Method, Uri};
use s3lite_ctx::Ctx;

fn head(target: &str, headers: &[(&str, &str)]) -> ReqHead {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        xhttp::hdr::add(&mut map, name, value);
    }
    ReqHead::new(&Method::PUT, &target.parse::<Uri>().unwrap(), &map, "10.1.2.3:4567", false)
}

fn go_map(entries: &[(&str, &[&str])]) -> xhttp::hdr::GoMap {
    entries.iter().map(|(key, values)| (key.to_string(), values.iter().map(|value| value.to_string()).collect())).collect()
}

fn is_invalid_argument(error: &Error) -> bool {
    matches!(error.downcast_ref::<RequestError>(), Some(RequestError::InvalidArgument))
}

#[test]
fn only_copy_replace_and_nothing_are_valid_directives() {
    assert!(is_directive_copy("COPY") && is_directive_copy(""), "no directive means copy");
    assert!(!is_directive_copy("copy") && !is_directive_copy("REPLACE"));
    assert!(is_directive_replace("REPLACE"));
    assert!(!is_directive_replace("") && !is_directive_replace("replace") && !is_directive_replace("COPY"));
    for valid in ["COPY", "", "REPLACE"] {
        assert!(is_directive_valid(valid), "{valid:?}");
    }
    for invalid in ["MOVE", "Copy", " COPY", "REPLACE "] {
        assert!(!is_directive_valid(invalid), "{invalid:?}");
    }
}

#[test]
fn a_location_is_valid_when_the_site_has_no_region_or_the_region_is_the_location() {
    let app = AppState::new();
    assert!(is_valid_location(app.host_ports(), "anywhere"), "a site without a region accepts any location");
    app.cells.cfg.site.write().region = "eu-west-1".to_string();
    assert!(is_valid_location(app.host_ports(), "eu-west-1"));
    assert!(!is_valid_location(app.host_ports(), "us-east-1"));
    assert!(!is_valid_location(app.host_ports(), ""));
}

#[test]
fn the_replication_header_tables_agree_with_each_other() {
    for (internal, header) in VALID_SSE_REPLICATION_HEADERS.iter() {
        assert_eq!(REPLICATION_TO_INTERNAL_HEADERS.get(header), Some(internal), "{header}");
        assert!(SUPPORTED_HEADERS.contains(header), "{header} is a supported header");
    }
    // The checksum header of an SSE-C replica is kept under its own name.
    assert_eq!(REPLICATION_TO_INTERNAL_HEADERS[REPLICATION_SSEC_CHECKSUM_HEADER], REPLICATION_SSEC_CHECKSUM_HEADER);
    assert_eq!(REPLICATION_TO_INTERNAL_HEADERS.len(), VALID_SSE_REPLICATION_HEADERS.len() + 1);
}

#[test]
fn a_header_wins_over_the_query_even_when_it_is_empty() {
    let request = head("/bucket/key?x-amz-tagging=from=query", &[("X-Amz-Tagging", "from=header")]);
    assert_eq!(get_request_header_or_query_value(&request, xhttp::AMZ_OBJECT_TAGGING), ("from=header".to_string(), true));
    let request = head("/bucket/key?x-amz-tagging=from=query", &[("X-Amz-Tagging", "")]);
    assert_eq!(get_request_header_or_query_value(&request, xhttp::AMZ_OBJECT_TAGGING), (String::new(), true));
}

#[test]
fn the_query_is_read_when_there_is_no_header_whatever_the_case_of_its_key() {
    for target in ["/b/k?x-amz-tagging=a%3Db", "/b/k?X-Amz-Tagging=a%3Db", "/b/k?X-AMZ-TAGGING=a%3Db"] {
        assert_eq!(get_request_header_or_query_value(&head(target, &[]), xhttp::AMZ_OBJECT_TAGGING), ("a=b".to_string(), true), "{target}");
    }
}

#[test]
fn a_field_that_is_nowhere_is_reported_missing() {
    let request = head("/b/k?other=1", &[("X-Other", "1")]);
    assert_eq!(get_request_header_or_query_value(&request, xhttp::AMZ_OBJECT_TAGGING), (String::new(), false));
}

#[test]
fn the_values_of_a_repeated_field_are_joined_with_commas() {
    let request = head("/b/k", &[("X-Amz-Tagging", "a=1"), ("x-amz-tagging", "b=2")]);
    assert_eq!(get_request_header_or_query_value(&request, xhttp::AMZ_OBJECT_TAGGING), ("a=1,b=2".to_string(), true));
    let request = head("/b/k?x-amz-tagging=a%3D1&x-amz-tagging=b%3D2", &[]);
    assert_eq!(get_request_header_or_query_value(&request, xhttp::AMZ_OBJECT_TAGGING), ("a=1,b=2".to_string(), true));
}

#[test]
fn a_field_is_found_under_the_other_usual_spellings_of_its_name() {
    // Preferred spelling first, then the canonical one, then the lower case one.
    let values = go_map(&[("X-Amz-Tagging", &["canonical"]), ("x-amz-tagging", &["lower"])]);
    assert_eq!(get_request_values(&values, "x-amz-tagging", "x-amz-tagging"), (Some(vec!["lower".to_string()]), true));
    assert_eq!(get_request_values(&values, "x-amz-tagging", "unrelated"), (Some(vec!["canonical".to_string()]), true));
    let lower_only = go_map(&[("x-amz-tagging", &["lower"])]);
    assert_eq!(get_request_values(&lower_only, "X-Amz-Tagging", "X-Amz-Tagging"), (Some(vec!["lower".to_string()]), true));
    let canonical_only = go_map(&[("X-Amz-Tagging", &["canonical"])]);
    assert_eq!(get_request_values(&canonical_only, "x-amz-tagging", "x-amz-tagging"), (Some(vec!["canonical".to_string()]), true));
}

#[test]
fn a_field_with_an_odd_case_is_found_and_the_smallest_spelling_wins() {
    let odd = go_map(&[("X-AMZ-TAGGING", &["upper"])]);
    assert_eq!(get_request_values(&odd, "X-Amz-Tagging", "X-Amz-Tagging"), (Some(vec!["upper".to_string()]), true));
    // Several odd spellings: the same one is picked whatever the order of the map.
    let spellings = ["X-AMZ-TAGGING", "X-Amz-TAGGING", "X-AMZ-Tagging", "x-AMZ-TAGGING", "x-amz-TAGGING", "X-amz-tagging", "x-AMZ-tagging", "x-Amz-Tagging"];
    let many: xhttp::hdr::GoMap = spellings.iter().map(|spelling| (spelling.to_string(), vec![format!("value of {spelling}")])).chain([("X-Unrelated".to_string(), vec!["other".to_string()])]).collect();
    for _ in 0..8 {
        let fresh = many.clone();
        assert_eq!(get_request_values(&fresh, "X-Amz-Tagging", "X-Amz-Tagging"), (Some(vec!["value of X-AMZ-TAGGING".to_string()]), true));
    }
    assert_eq!(get_request_values(&many, "X-Missing", "X-Missing"), (None, false));
    assert_eq!(get_request_values(&xhttp::hdr::GoMap::new(), "X-Amz-Tagging", "X-Amz-Tagging"), (None, false));
}

#[test]
fn the_user_metadata_and_the_supported_headers_of_a_request_become_its_metadata() {
    let ctx = Ctx::background();
    let request = head(
        "/b/k",
        &[
            ("Content-Type", "text/plain"),
            ("Cache-Control", "no-cache"),
            ("Content-Language", "de"),
            ("Content-Disposition", "inline"),
            ("Expires", "never"),
            ("X-Amz-Meta-Colour", "red"),
            ("x-amz-meta-multi", "one"),
            ("x-amz-meta-multi", "two"),
            ("X-Minio-Meta-Shape", "round"),
            ("X-Amz-Metadata", "not user metadata"),
            ("X-Custom", "ignored"),
        ],
    );
    let metadata = extract_metadata_from_req(&ctx, &request).unwrap();
    assert_eq!(metadata, expected_metadata());
}

/// The metadata the request of the test above carries.
fn expected_metadata() -> HashMap<String, String> {
    [
        ("content-type", "text/plain"),
        ("cache-control", "no-cache"),
        ("content-language", "de"),
        ("content-disposition", "inline"),
        ("expires", "never"),
        ("X-Amz-Meta-Colour", "red"),
        ("X-Amz-Meta-Multi", "one,two"),
        ("X-Minio-Meta-Shape", "round"),
    ]
    .iter()
    .map(|(key, value)| (key.to_string(), value.to_string()))
    .collect()
}

#[test]
fn a_request_without_a_content_type_gets_the_binary_one() {
    let metadata = extract_metadata_from_req(&Ctx::background(), &head("/b/k", &[])).unwrap();
    assert_eq!(metadata, HashMap::from([("content-type".to_string(), "binary/octet-stream".to_string())]));
}

#[test]
fn the_query_of_a_request_can_carry_metadata_and_a_header_overrides_it() {
    let ctx = Ctx::background();
    let request = head("/b/k?content-type=text%2Fcsv&x-amz-meta-from=query&x-amz-storage-class=STANDARD_IA", &[]);
    let metadata = extract_metadata_from_req(&ctx, &request).unwrap();
    assert_eq!(metadata["content-type"], "text/csv");
    assert_eq!(metadata["x-amz-meta-from"], "query");
    assert_eq!(metadata[xhttp::AMZ_STORAGE_CLASS], "STANDARD_IA");
    let request = head("/b/k?content-type=text%2Fcsv&x-amz-storage-class=STANDARD_IA", &[("Content-Type", "text/html"), ("X-Amz-Storage-Class", "REDUCED_REDUNDANCY")]);
    let metadata = extract_metadata_from_req(&ctx, &request).unwrap();
    assert_eq!(metadata["content-type"], "text/html");
    assert_eq!(metadata[xhttp::AMZ_STORAGE_CLASS], "REDUCED_REDUNDANCY");
}

#[test]
fn the_tags_and_the_storage_class_follow_the_effective_value_of_the_request() {
    let ctx = Ctx::background();
    // Both in the query only: they are the metadata of the request.
    let metadata = extract_metadata_from_req(&ctx, &head("/b/k?X-Amz-Tagging=a%3Db&X-Amz-Storage-Class=GLACIER", &[])).unwrap();
    assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], "a=b");
    assert_eq!(metadata[xhttp::AMZ_STORAGE_CLASS], "GLACIER");
    // An empty header is still the effective value.
    let metadata = extract_metadata_from_req(&ctx, &head("/b/k?x-amz-tagging=a%3Db", &[("X-Amz-Tagging", "")])).unwrap();
    assert_eq!(metadata[xhttp::AMZ_OBJECT_TAGGING], "");
    // Neither of them anywhere: neither is in the metadata.
    let metadata = extract_metadata_from_req(&ctx, &head("/b/k", &[])).unwrap();
    assert!(!metadata.contains_key(xhttp::AMZ_OBJECT_TAGGING) && !metadata.contains_key(xhttp::AMZ_STORAGE_CLASS));
}

#[test]
fn a_streaming_content_encoding_is_trimmed_to_what_the_object_is_stored_with() {
    let ctx = Ctx::background();
    let metadata = extract_metadata_from_req(&ctx, &head("/b/k", &[("Content-Encoding", "aws-chunked,gzip")])).unwrap();
    assert_eq!(metadata["content-encoding"], "gzip");
    let metadata = extract_metadata_from_req(&ctx, &head("/b/k", &[("Content-Encoding", "aws-chunked")])).unwrap();
    assert!(!metadata.contains_key("content-encoding"), "nothing is left of the encoding");
    let metadata = extract_metadata_from_req(&ctx, &head("/b/k", &[("Content-Encoding", "br")])).unwrap();
    assert_eq!(metadata["content-encoding"], "br");
}

#[test]
fn the_unencrypted_size_and_digest_a_client_claims_are_dropped() {
    let ctx = Ctx::background();
    let request = head(
        "/b/k",
        &[("X-Amz-Meta-X-Amz-Unencrypted-Content-Length", "5"), ("x-amz-meta-x-amz-unencrypted-content-md5", "abc"), ("X-Amz-Meta-Kept", "yes")],
    );
    let metadata = extract_metadata_from_req(&ctx, &request).unwrap();
    assert_eq!(metadata.keys().map(String::as_str).collect::<HashSet<_>>(), HashSet::from(["content-type", "X-Amz-Meta-Kept"]));
    // The same through the query, whatever the case of its keys.
    let metadata = extract_metadata_from_req(&ctx, &head("/b/k?X-AMZ-META-X-AMZ-UNENCRYPTED-CONTENT-LENGTH=5", &[])).unwrap();
    assert_eq!(metadata.keys().map(String::as_str).collect::<Vec<_>>(), vec!["content-type"]);
}

#[test]
fn metadata_is_taken_from_the_maps_in_order_and_the_later_one_wins() {
    let query = go_map(&[("x-amz-meta-a", &["query"]), ("content-type", &["text/csv"])]);
    let headers = go_map(&[("X-Amz-Meta-A", &["header"])]);
    let metadata = extract_metadata(&Ctx::background(), &[&query, &headers]).unwrap();
    // Different spellings of a key stay different entries: the user metadata keeps the spelling it came with.
    assert_eq!(metadata["x-amz-meta-a"], "query");
    assert_eq!(metadata["X-Amz-Meta-A"], "header");
    assert_eq!(metadata["content-type"], "text/csv");
    assert_eq!(extract_metadata(&Ctx::background(), &[]).unwrap(), HashMap::from([("content-type".to_string(), "binary/octet-stream".to_string())]));
}

#[test]
fn metadata_cannot_be_extracted_from_a_missing_map() {
    let ctx = Ctx::background();
    let mut map = HashMap::new();
    let error = extract_metadata_from_mime(&ctx, None, &mut map).unwrap_err();
    assert!(is_invalid_argument(&error), "{error:?}");
    assert!(map.is_empty());
    let error = extract_replication_metadata_from_mime(&ctx, None, &mut map).unwrap_err();
    assert!(is_invalid_argument(&error), "{error:?}");
    assert!(map.is_empty());
}

#[test]
fn the_replication_headers_are_not_ordinary_metadata_but_are_restored_for_a_trusted_write() {
    let ctx = Ctx::background();
    let sealed = "X-Minio-Replication-Server-Side-Encryption-Sealed-Key";
    let headers = go_map(&[
        (sealed, &["sealed"]),
        ("X-Minio-Replication-Actual-Object-Size", &["12"]),
        (REPLICATION_SSEC_CHECKSUM_HEADER, &["crc", "more"]),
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
        (REPLICATION_SSEC_CHECKSUM_HEADER.to_string(), "crc,more".to_string()),
    ]
    .into_iter()
    .collect();
    assert_eq!(restored, expected);
    // The spelling of the header names does not matter.
    let lower = go_map(&[("x-minio-replication-encrypted-multipart", &["true"])]);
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
    assert!(!params.contains_key(xhttp::SRV_SOURCE_REPLICATION_REQUEST));
    let trusted = with_replication_trust(&untrusted, true, false);
    assert!(is_trusted_replication(&trusted));
    let params = extract_req_params(&cred, "r".to_string(), &request, &trusted);
    assert_eq!(params[xhttp::SRV_SOURCE_REPLICATION_REQUEST], "");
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
        ("AWS-chunked", "AWS-chunked"),
        ("aws-chunked,aws-chunked", ""),
        ("aws-chunked, gzip", " gzip"),
    ] {
        assert_eq!(trim_aws_chunked_content_encoding(encoding), trimmed, "{encoding:?}");
    }
}
