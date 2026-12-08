use crate::internal::http as xhttp;
use crate::cmd::{AppState, REPLICATION_TO_INTERNAL_HEADERS, ReqHead, SUPPORTED_HEADERS, VALID_SSE_REPLICATION_HEADERS, extract_metadata, extract_metadata_from_mime, extract_metadata_from_req, extract_replication_metadata_from_mime, get_request_header_or_query_value, get_request_values, is_directive_copy, is_directive_replace, is_directive_valid, is_valid_location};
use anyhow::Error;
use std::collections::{HashMap, HashSet};
use s3lite_types::reloc::replication::REPLICATION_SSEC_CHECKSUM_HEADER;
use s3lite_types::domain::types::RequestError;
use http::{HeaderMap, Method, Uri};
use s3lite_ctx::Ctx;

pub(super) fn head(target: &str, headers: &[(&str, &str)]) -> ReqHead {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        xhttp::hdr::add(&mut map, name, value);
    }
    ReqHead::new(&Method::PUT, &target.parse::<Uri>().unwrap(), &map, "10.1.2.3:4567", false)
}

pub(super) fn wire_map(entries: &[(&str, &[&str])]) -> xhttp::hdr::WireMap {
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
    assert_eq!(REPLICATION_TO_INTERNAL_HEADERS[REPLICATION_SSEC_CHECKSUM_HEADER.get()], REPLICATION_SSEC_CHECKSUM_HEADER.get());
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
    let values = wire_map(&[("X-Amz-Tagging", &["canonical"]), ("x-amz-tagging", &["lower"])]);
    assert_eq!(get_request_values(&values, "x-amz-tagging", "x-amz-tagging"), (Some(vec!["lower".to_string()]), true));
    assert_eq!(get_request_values(&values, "x-amz-tagging", "unrelated"), (Some(vec!["canonical".to_string()]), true));
    let lower_only = wire_map(&[("x-amz-tagging", &["lower"])]);
    assert_eq!(get_request_values(&lower_only, "X-Amz-Tagging", "X-Amz-Tagging"), (Some(vec!["lower".to_string()]), true));
    let canonical_only = wire_map(&[("X-Amz-Tagging", &["canonical"])]);
    assert_eq!(get_request_values(&canonical_only, "x-amz-tagging", "x-amz-tagging"), (Some(vec!["canonical".to_string()]), true));
}

#[test]
fn a_field_with_an_odd_case_is_found_and_the_smallest_spelling_wins() {
    let odd = wire_map(&[("X-AMZ-TAGGING", &["upper"])]);
    assert_eq!(get_request_values(&odd, "X-Amz-Tagging", "X-Amz-Tagging"), (Some(vec!["upper".to_string()]), true));
    // Several odd spellings: the same one is picked whatever the order of the map.
    let spellings = ["X-AMZ-TAGGING", "X-Amz-TAGGING", "X-AMZ-Tagging", "x-AMZ-TAGGING", "x-amz-TAGGING", "X-amz-tagging", "x-AMZ-tagging", "x-Amz-Tagging"];
    let many: xhttp::hdr::WireMap = spellings.iter().map(|spelling| (spelling.to_string(), vec![format!("value of {spelling}")])).chain([("X-Unrelated".to_string(), vec!["other".to_string()])]).collect();
    for _ in 0..8 {
        let fresh = many.clone();
        assert_eq!(get_request_values(&fresh, "X-Amz-Tagging", "X-Amz-Tagging"), (Some(vec!["value of X-AMZ-TAGGING".to_string()]), true));
    }
    assert_eq!(get_request_values(&many, "X-Missing", "X-Missing"), (None, false));
    assert_eq!(get_request_values(&xhttp::hdr::WireMap::new(), "X-Amz-Tagging", "X-Amz-Tagging"), (None, false));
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
            ("X-S3lite-Meta-Shape", "round"),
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
        ("X-S3lite-Meta-Shape", "round"),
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
    let query = wire_map(&[("x-amz-meta-a", &["query"]), ("content-type", &["text/csv"])]);
    let headers = wire_map(&[("X-Amz-Meta-A", &["header"])]);
    let metadata = extract_metadata(&Ctx::background(), &[&query, &headers]);
    // Different spellings of a key stay different entries: the user metadata keeps the spelling it came with.
    assert_eq!(metadata["x-amz-meta-a"], "query");
    assert_eq!(metadata["X-Amz-Meta-A"], "header");
    assert_eq!(metadata["content-type"], "text/csv");
    assert_eq!(extract_metadata(&Ctx::background(), &[]), HashMap::from([("content-type".to_string(), "binary/octet-stream".to_string())]));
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
