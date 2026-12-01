use super::*;
use s3lite_types::reloc::api_errors::{ERR_AUTHORIZATION_HEADER_MALFORMED, ERR_INVALID_PART_NUMBER, ERR_PRECONDITION_FAILED};

#[test]
fn a_table_entry_becomes_the_s3_error_of_its_code_and_status() {
    let error = from_api(APIError {
        code: "PreconditionFailed".to_string(),
        description: "At least one of the pre-conditions you specified did not hold".to_string(),
        http_status_code: 412,
        ..Default::default()
    });
    assert_eq!((error.code().as_str(), error.message()), ("PreconditionFailed", Some("At least one of the pre-conditions you specified did not hold")));
    assert_eq!(error.status_code(), Some(http::StatusCode::PRECONDITION_FAILED));
}

#[test]
fn a_code_the_s3_surface_has_no_variant_for_travels_as_a_custom_code() {
    let error = from_api(APIError {
        code: "NoSuchCodeOnTheWire".to_string(),
        description: "kept for the client".to_string(),
        http_status_code: 500,
        ..Default::default()
    });
    assert_eq!(error.code(), &S3ErrorCode::Custom("NoSuchCodeOnTheWire".into()), "s3s keeps a code it has no variant for");
    assert_eq!(error.message(), Some("kept for the client"), "the text of our table still travels");
    assert_eq!(error.status_code(), Some(http::StatusCode::INTERNAL_SERVER_ERROR));
}

#[test]
fn a_code_of_the_table_answers_with_the_status_of_its_entry() {
    let part = from_code(ERR_INVALID_PART_NUMBER);
    assert_eq!((part.code().as_str(), part.status_code()), ("InvalidPartNumber", Some(http::StatusCode::RANGE_NOT_SATISFIABLE)));
    assert_eq!(from_code(ERR_PRECONDITION_FAILED).status_code(), Some(http::StatusCode::PRECONDITION_FAILED));
}

#[test]
fn a_malformed_authorization_header_names_the_region_it_expected() {
    let site = from_code_in("eu-west-1", ERR_AUTHORIZATION_HEADER_MALFORMED);
    assert_eq!(site.message(), Some("The authorization header is malformed; the region is wrong; expecting 'eu-west-1'."));
    assert_eq!(site.status_code(), Some(http::StatusCode::BAD_REQUEST));
    let table = from_code(ERR_AUTHORIZATION_HEADER_MALFORMED);
    assert_eq!(table.message(), Some("The authorization header is malformed; the region is wrong; expecting 'us-east-1'."), "without a site the text of the table stays");
}

#[test]
fn a_status_with_no_code_of_its_own_carries_the_status_and_no_message() {
    let not_modified = status_only("NotModified", http::StatusCode::NOT_MODIFIED);
    assert_eq!(not_modified.status_code(), Some(http::StatusCode::NOT_MODIFIED));
    assert!(not_modified.message().unwrap_or_default().is_empty(), "a 304 answers with an empty body");
    assert_eq!(status_only("PreconditionFailed", http::StatusCode::PRECONDITION_FAILED).code().as_str(), "PreconditionFailed", "a code s3s knows is kept");
}

#[test]
fn a_failure_of_the_object_layer_is_mapped_through_the_table() {
    for error in [
        std::io::Error::other("the drive is gone"),
        std::io::Error::from(std::io::ErrorKind::PermissionDenied),
    ] {
        let error = from_err(&Ctx::background(), &anyhow::Error::new(error));
        assert_eq!(error.code(), &S3ErrorCode::InternalError);
        assert_eq!(error.status_code(), Some(http::StatusCode::INTERNAL_SERVER_ERROR));
    }
}
