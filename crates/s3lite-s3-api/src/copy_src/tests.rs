//! The copy-source preconditions of CopyObject and UploadPartCopy: which `x-amz-copy-source-if-*` header answers 412,
//! which lets the copy go on, and the verdict the copy pipeline puts on an authorization code.
use super::*;
use crate::ctx::head_of;
use http::HeaderMap;
use s3lite_http::internal::http::ConnMeta;
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::ERR_PRECONDITION_FAILED;

const STORED: &str = "Tue, 14 Nov 2023 22:13:20 GMT";

#[test]
fn a_copy_source_must_name_a_bucket_and_an_object() {
    let (request, _) = crate::doubles_tests::request(
        "CopyObject", ("records", "archive"), http::Method::PUT, "/records/archive",
        HeaderMap::new(), (), crate::doubles_tests::ScriptedObjects::default(),
    );
    let context = Cx::of(&request);
    for header in ["/records/", "arn:aws:s3:us-east-1:123456789012:accesspoint/reports/object/archive"] {
        assert!(s3s::dto::CopySource::parse(header).is_ok(), "{header}");
        let error = Source::parse(&context, header, true).err().expect("no bucket-and-key source was named");
        assert_eq!(error.code(), from_code(ERR_INVALID_COPY_SOURCE).code());
    }
}

fn head(pairs: &[(&str, &str)]) -> ReqHead {
    let mut headers = HeaderMap::new();
    for (name, value) in pairs {
        headers.insert(
            http::HeaderName::from_bytes(name.as_bytes()).expect("a valid header name"),
            http::HeaderValue::from_str(value).expect("a valid header value"),
        );
    }
    head_of(&http::Method::GET, &http::Uri::from_static("/bucket/key"), &headers, &ConnMeta::detached())
}

fn source() -> ObjectInfo {
    ObjectInfo {
        e_tag: "5b3c2a8-3".to_string(),
        mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"),
        ..Default::default()
    }
}

#[test]
fn a_source_without_a_modification_time_is_not_checked_at_all() {
    let asked = head(&[(xhttp::AMZ_COPY_SOURCE_IF_MATCH, "\"00000000\"")]);
    assert!(precondition(&asked, &ObjectInfo::default()).is_none(), "a source that is not there has neither a modification time nor an ETag to compare");
}

#[test]
fn a_copy_request_without_any_copy_condition_is_not_refused() {
    assert!(precondition(&head(&[]), &source()).is_none());
}

#[test]
fn a_copy_source_if_match_of_another_etag_answers_precondition_failed() {
    let asked = head(&[(xhttp::AMZ_COPY_SOURCE_IF_MATCH, "\"00000000\"")]);
    let refused = precondition(&asked, &source()).expect("the client named a source version that is not the stored one");
    assert_eq!(refused.code(), from_code(ERR_PRECONDITION_FAILED).code());
    assert_eq!(refused.status_code(), Some(http::StatusCode::PRECONDITION_FAILED));
}

#[test]
fn a_copy_source_if_match_of_the_stored_etag_lets_the_copy_go_on() {
    let quoted = head(&[(xhttp::AMZ_COPY_SOURCE_IF_MATCH, "\"5b3c2a8-3\"")]);
    assert!(precondition(&quoted, &source()).is_none());
    let star = head(&[(xhttp::AMZ_COPY_SOURCE_IF_MATCH, "*")]);
    assert!(precondition(&star, &source()).is_none(), "a star matches every source ETag");
}

#[test]
fn copy_source_if_match_takes_precedence_over_if_unmodified_since() {
    let stale = "Tue, 14 Nov 2023 22:13:19 GMT";
    let matching = head(&[
        (xhttp::AMZ_COPY_SOURCE_IF_MATCH, "\"5b3c2a8-3\""),
        (xhttp::AMZ_COPY_SOURCE_IF_UNMODIFIED_SINCE, stale),
    ]);
    assert!(precondition(&matching, &source()).is_none());

    let mismatching = head(&[
        (xhttp::AMZ_COPY_SOURCE_IF_MATCH, "\"00000000\""),
        (xhttp::AMZ_COPY_SOURCE_IF_UNMODIFIED_SINCE, STORED),
    ]);
    assert_eq!(
        precondition(&mismatching, &source()).unwrap().status_code(),
        Some(http::StatusCode::PRECONDITION_FAILED)
    );
}

#[test]
fn a_copy_source_if_none_match_of_the_stored_etag_answers_precondition_failed() {
    let quoted = head(&[(xhttp::AMZ_COPY_SOURCE_IF_NONE_MATCH, "\"5b3c2a8-3\"")]);
    assert!(precondition(&quoted, &source()).is_some(), "the client already holds this source, so the copy must not repeat");
    let star = head(&[(xhttp::AMZ_COPY_SOURCE_IF_NONE_MATCH, "*")]);
    assert!(precondition(&star, &source()).is_some(), "a star matches every source ETag");
}

#[test]
fn a_copy_source_if_none_match_of_another_etag_lets_the_copy_go_on() {
    let asked = head(&[(xhttp::AMZ_COPY_SOURCE_IF_NONE_MATCH, "\"00000000\"")]);
    assert!(precondition(&asked, &source()).is_none());
}

#[test]
fn a_copy_source_not_newer_than_copy_source_if_modified_since_answers_precondition_failed() {
    let asked = head(&[(xhttp::AMZ_COPY_SOURCE_IF_MODIFIED_SINCE, STORED)]);
    assert!(precondition(&asked, &source()).is_some(), "the header carries whole seconds, so a source of that very second is not newer than it");
}

#[test]
fn a_copy_source_modified_after_copy_source_if_modified_since_lets_the_copy_go_on() {
    let asked = head(&[(xhttp::AMZ_COPY_SOURCE_IF_MODIFIED_SINCE, "Tue, 14 Nov 2023 22:13:19 GMT")]);
    assert!(precondition(&asked, &source()).is_none(), "the source was modified one second after the time the client names");
}

#[test]
fn a_copy_source_modified_after_copy_source_if_unmodified_since_answers_precondition_failed() {
    let asked = head(&[(xhttp::AMZ_COPY_SOURCE_IF_UNMODIFIED_SINCE, "Tue, 14 Nov 2023 22:13:19 GMT")]);
    assert!(precondition(&asked, &source()).is_some(), "the source changed after the time the client names, so it is not unmodified");
}

#[test]
fn a_copy_source_not_newer_than_copy_source_if_unmodified_since_lets_the_copy_go_on() {
    let same = head(&[(xhttp::AMZ_COPY_SOURCE_IF_UNMODIFIED_SINCE, STORED)]);
    assert!(precondition(&same, &source()).is_none(), "a source modified in the very second of the header was not modified after it");
    let older = head(&[(xhttp::AMZ_COPY_SOURCE_IF_UNMODIFIED_SINCE, "Tue, 14 Nov 2023 22:13:21 GMT")]);
    assert!(precondition(&older, &source()).is_none(), "the source is older than the time the client names");
}

#[test]
fn an_unparsable_copy_source_date_is_not_a_condition_at_all() {
    let modified = head(&[(xhttp::AMZ_COPY_SOURCE_IF_MODIFIED_SINCE, "not a date")]);
    assert!(precondition(&modified, &source()).is_none());
    let unmodified = head(&[(xhttp::AMZ_COPY_SOURCE_IF_UNMODIFIED_SINCE, "not a date")]);
    assert!(precondition(&unmodified, &source()).is_none());
}

#[test]
fn the_refusal_carries_the_etag_and_the_modification_time_of_the_source() {
    let asked = head(&[(xhttp::AMZ_COPY_SOURCE_IF_MATCH, "\"00000000\"")]);
    let stored = source();
    let refused = precondition(&asked, &stored).expect("a refused copy precondition");
    let sent = refused.headers().expect("the refusal carries the headers of the source it refuses");
    let shown = |name: &str| sent.get(name).and_then(|value| value.to_str().ok());
    assert_eq!(shown("ETag"), Some("\"5b3c2a8-3\""), "the client sees which source version it was refused");
    assert_eq!(shown("Last-Modified"), Some(stored.mod_time.to_http_date().as_str()), "and when that source was last modified");
}

#[test]
fn a_source_of_the_stored_second_counts_as_modified_only_from_the_next_second_on() {
    let stored = Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range");
    let earlier = Timestamp::from_unix(1_700_000_000 - 1, 0).expect("an instant in range");
    assert!(modified_since(&stored, earlier), "one second after the time of the header the source counts as modified");
    assert!(!modified_since(&stored, stored), "the header carries whole seconds, so a source of that very second was not modified after it");
    assert!(!modified_since(&stored, stored + std::time::Duration::from_secs(1)), "a source older than the header is not modified since it");
}

#[test]
fn an_authorization_verdict_of_none_passes_and_any_other_code_is_an_error() {
    assert!(verdict(ERR_NONE).is_ok());
    let refused = verdict(ERR_INVALID_COPY_SOURCE).expect_err("a code that is not none is a refusal");
    assert_eq!(refused.code().as_str(), "InvalidArgument", "an unparsable copy source is answered as an invalid argument");
    assert_eq!(refused.status_code(), Some(http::StatusCode::BAD_REQUEST));
}
