use super::*;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use http::Method;
use s3lite_types::reloc::api_errors::ERR_INVALID_STORAGE_CLASS;

#[test]
fn a_copy_validates_the_storage_class_from_the_same_source_used_by_the_write() {
    let uri = "/records/copy?x-amz-storage-class=invalid";
    let validate = |request_headers| {
        let (request, _, _) = request_with_metadata(
            "CopyObject", ("records", "copy"), Method::PUT, uri, request_headers,
            (), ScriptedObjects::default(), ScriptPolicy::default(), ScriptMetadata::default(),
        );
        validate_request(&Write::open(&request, "records", "copy"))
    };

    let error = validate(HeaderMap::new()).unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INVALID_STORAGE_CLASS).code());
    assert!(validate(headers(&[(xhttp::AMZ_STORAGE_CLASS, "STANDARD")])).is_ok());
}
