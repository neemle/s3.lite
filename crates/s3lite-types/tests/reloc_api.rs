//! Contract tests of the relocated S3 API vocabulary (R4 `api_shapes`, R8 `api_errors`), through the public paths.
use anyhow::anyhow;
use s3lite_types::reloc::api_errors::{
    APIErrorCode, APIErrorResponse, API_ERR_CODE_END, ERROR_CODES, ERR_ACCESS_DENIED,
    ERR_ADMIN_CONFIG_INVALID_IDP_TYPE, ERR_AUTHORIZATION_HEADER_MALFORMED, ERR_BAD_DIGEST,
    ERR_HEAL_ALREADY_RUNNING, ERR_HEAL_OVERLAPPING_PATHS, ERR_INTERNAL_ERROR,
    ERR_INVALID_COPY_SOURCE, ERR_NONE, ERR_NO_SUCH_BUCKET, ERR_SLOW_DOWN,
};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_types::reloc::api_shapes::{Bucket, Metadata, MetadataItem, Object, ObjectInternalInfo, Owner};

#[test]
fn metadata_set_adds_new_keys_and_replaces_duplicates_in_place() {
    let mut metadata = Metadata::default();
    metadata.set("a", "1");
    metadata.set("b", "2");
    metadata.set("a", "3");
    let items: Vec<(&str, &str)> = metadata.items.iter().map(|i| (i.key.as_str(), i.value.as_str())).collect();
    assert_eq!(items, vec![("a", "3"), ("b", "2")]);
}

#[test]
fn metadata_serializes_as_a_map_in_item_order() {
    let mut metadata = Metadata::default();
    metadata.set("z", "1");
    metadata.set("a", "2");
    assert_eq!(serde_json::to_string(&metadata).unwrap(), r#"{"z":"1","a":"2"}"#);
}

#[test]
fn object_skips_absent_owner_empty_metadata_empty_tags_and_internal_info() {
    let object = Object { key: "k".into(), size: 3, ..Default::default() };
    let value = serde_json::to_value(&object).unwrap();
    let keys: Vec<&str> = value.as_object().unwrap().keys().map(std::string::String::as_str).collect();
    assert_eq!(keys, vec!["Key", "LastModified", "ETag", "Size", "StorageClass"]);

    let full = Object {
        owner: Some(Owner { id: "i".into(), display_name: "d".into() }),
        user_metadata: Some(Metadata { items: vec![MetadataItem { key: "x".into(), value: "y".into() }] }),
        user_tags: "t=1".into(),
        internal: Some(ObjectInternalInfo { k: 4, parity_blocks: 2 }),
        ..Default::default()
    };
    let value = serde_json::to_value(&full).unwrap();
    assert_eq!(value["UserMetadata"]["x"], "y");
    assert_eq!((value["Internal"]["K"].as_i64(), value["Internal"]["M"].as_i64()), (Some(4), Some(2)));
    assert_eq!((value["Owner"]["ID"].as_str(), value["UserTags"].as_str()), (Some("i"), Some("t=1")));

    let empty_meta = Object { user_metadata: Some(Metadata::default()), ..Default::default() };
    assert!(serde_json::to_value(&empty_meta).unwrap().get("UserMetadata").is_none(), "an empty metadata map is not emitted");
}

#[test]
fn owner_deserializes_with_missing_fields_defaulted() {
    let owner: Owner = serde_json::from_str(r#"{"ID":"abc"}"#).unwrap();
    assert_eq!((owner.id.as_str(), owner.display_name.as_str()), ("abc", ""));
}

#[test]
fn bucket_serializes_name_and_creation_date() {
    let bucket = Bucket { name: "photos".into(), creation_date: "2024-01-02T03:04:05.000Z".into() };
    assert_eq!(serde_json::to_string(&bucket).unwrap(), r#"{"Name":"photos","CreationDate":"2024-01-02T03:04:05.000Z"}"#);
}

#[test]
fn error_codes_keep_the_go_iota_numbering_and_names() {
    assert_eq!((ERR_NONE.0, ERR_ACCESS_DENIED.0, ERR_INTERNAL_ERROR.0, ERR_NO_SUCH_BUCKET.0), (0, 1, 7, 34));
    assert_eq!((ERR_SLOW_DOWN.0, API_ERR_CODE_END.0), (333, 334));
    assert_eq!(ERR_NONE.string(), "None");
    assert_eq!(ERR_ACCESS_DENIED.string(), "AccessDenied");
    assert_eq!(ERR_SLOW_DOWN.string(), "SlowDown");
    assert_eq!(API_ERR_CODE_END.string(), "apiErrCodeEnd");
}

#[test]
fn error_code_string_of_an_unknown_value_names_the_number() {
    assert_eq!(APIErrorCode(9999).string(), "APIErrorCode(9999)");
    assert_eq!(APIErrorCode(-1).string(), "APIErrorCode(-1)");
}

#[test]
fn every_code_below_the_end_marker_has_a_name_and_a_table_entry_except_none() {
    for n in 1..API_ERR_CODE_END.0 {
        let code = APIErrorCode(n);
        assert!(!code.string().starts_with("APIErrorCode("), "code {n} has no stringer name");
        let error_codes = ERROR_CODES.get(&code).unwrap_or_else(|| panic!("code {n} ({}) has no table entry", code.string()));
        assert!(!error_codes.code.is_empty(), "{}", code.string());
        // as in the Go table, the two heal codes have an empty description (the admin API fills it per request)
        assert_eq!(error_codes.description.is_empty(), [ERR_HEAL_ALREADY_RUNNING, ERR_HEAL_OVERLAPPING_PATHS].contains(&code), "{}", code.string());
        assert!((400..600).contains(&error_codes.http_status_code), "{} -> {}", code.string(), error_codes.http_status_code);
    }
    assert!(ERROR_CODES.get(&ERR_NONE).is_none(), "ErrNone has no entry: a lookup falls back to the internal error");
}

#[test]
fn table_entries_carry_the_s3_codes_and_http_statuses() {
    let error_codes = &ERROR_CODES[&ERR_INVALID_COPY_SOURCE];
    assert_eq!((error_codes.code.as_str(), error_codes.http_status_code), ("InvalidArgument", 400));
    let error_codes = &ERROR_CODES[&ERR_ACCESS_DENIED];
    assert_eq!((error_codes.code.as_str(), error_codes.http_status_code), ("AccessDenied", 403));
    let error_codes = &ERROR_CODES[&ERR_NO_SUCH_BUCKET];
    assert_eq!((error_codes.code.as_str(), error_codes.http_status_code), ("NoSuchBucket", 404));
    let error_codes = &ERROR_CODES[&ERR_SLOW_DOWN];
    assert_eq!(error_codes.http_status_code, 503);
}

#[test]
fn lookup_of_an_unknown_code_falls_back_to_the_internal_error() {
    let internal = ERROR_CODES.to_api_err_with_region(ERR_INTERNAL_ERROR, None, "");
    assert_eq!(internal.code, "InternalError");
    assert_eq!(ERROR_CODES.to_api_err_with_region(ERR_NONE, None, ""), internal);
    assert_eq!(ERROR_CODES.to_api_err_with_region(APIErrorCode(9999), None, ""), internal);
}

#[test]
fn lookup_appends_the_error_text_to_the_description() {
    let plain = ERROR_CODES.to_api_err_with_region(ERR_BAD_DIGEST, None, "");
    let error = anyhow::anyhow!("disk 3 offline");
    let with = ERROR_CODES.to_api_err_with_region(ERR_BAD_DIGEST, Some(&error), "");
    assert_eq!(with.description, format!("{} (disk 3 offline)", plain.description));
    assert_eq!((with.code, with.http_status_code), (plain.code, plain.http_status_code));
}

#[test]
fn only_the_malformed_authorization_header_names_the_region() {
    let plain = ERROR_CODES.to_api_err_with_region(ERR_AUTHORIZATION_HEADER_MALFORMED, None, "");
    let named = ERROR_CODES.to_api_err_with_region(ERR_AUTHORIZATION_HEADER_MALFORMED, None, "eu-west-1");
    assert_ne!(plain.description, named.description);
    assert_eq!(named.description, "The authorization header is malformed; the region is wrong; expecting 'eu-west-1'.");
    let other = ERROR_CODES.to_api_err_with_region(ERR_BAD_DIGEST, None, "eu-west-1");
    assert_eq!(other, ERROR_CODES.to_api_err_with_region(ERR_BAD_DIGEST, None, ""));
    // with an error attached the region text replaces the whole description (Go order: err first, then region)
    let error = anyhow::anyhow!("x");
    let both = ERROR_CODES.to_api_err_with_region(ERR_AUTHORIZATION_HEADER_MALFORMED, Some(&error), "eu-west-1");
    assert_eq!(both.description, named.description);
}

#[test]
fn error_response_body_has_the_s3_field_names_and_omits_empty_optionals() {
    let api_error_response = APIErrorResponse { code: "NoSuchKey".into(), message: "gone".into(), resource: "/b/o".into(), request_id: "r1".into(), host_id: "h1".into(), ..Default::default() };
    let value = serde_json::to_value(&api_error_response).unwrap();
    let keys: Vec<&str> = value.as_object().unwrap().keys().map(std::string::String::as_str).collect();
    assert_eq!(keys, vec!["Code", "Message", "Resource", "RequestId", "HostId"]);
    let full = APIErrorResponse { key: "k".into(), bucket_name: "b".into(), region: "r".into(), actual_object_size: "5".into(), range_requested: "0-1".into(), ..api_error_response };
    let value = serde_json::to_value(&full).unwrap();
    for k in ["Key", "BucketName", "Region", "ActualObjectSize", "RangeRequested"] {
        assert!(value.get(k).is_some(), "{k}");
    }
    let back: APIErrorResponse = serde_json::from_value(value).unwrap();
    assert_eq!((back.code.as_str(), back.request_id.as_str(), back.bucket_name.as_str()), ("NoSuchKey", "r1", "b"));
}

#[test]
fn idp_type_error_description_lists_the_valid_types() {
    let error_codes = &ERROR_CODES[&ERR_ADMIN_CONFIG_INVALID_IDP_TYPE].description;
    assert!(error_codes.starts_with("Invalid IDP configuration type - must be one of "));
    assert!(error_codes.contains("ldap") && error_codes.contains("openid"), "{error_codes}");
    assert!(!error_codes.contains("Lazy"), "{error_codes}");
}
