//! Contract tests of the relocated S3 API vocabulary (R4 `api_shapes`, R8 `api_errors`), through the public paths.
use s3lite_types::reloc::api_errors::*;
use s3lite_types::reloc::api_shapes::*;

#[test]
fn mime_constants_and_part_limit_keep_their_values() {
    assert_eq!((mimeNone, mimeJSON, mimeXML), ("", "application/json", "application/xml"));
    assert_eq!(maxPartsList, 10000);
}

#[test]
fn metadata_set_adds_new_keys_and_replaces_duplicates_in_place() {
    let mut m = Metadata::default();
    m.Set("a", "1");
    m.Set("b", "2");
    m.Set("a", "3");
    let items: Vec<(&str, &str)> = m.Items.iter().map(|i| (i.Key.as_str(), i.Value.as_str())).collect();
    assert_eq!(items, vec![("a", "3"), ("b", "2")]);
}

#[test]
fn metadata_serializes_as_a_map_in_item_order() {
    let mut m = Metadata::default();
    m.Set("z", "1");
    m.Set("a", "2");
    assert_eq!(serde_json::to_string(&m).unwrap(), r#"{"z":"1","a":"2"}"#);
}

#[test]
fn object_skips_absent_owner_empty_metadata_empty_tags_and_internal_info() {
    let o = Object { Key: "k".into(), Size: 3, ..Default::default() };
    let v = serde_json::to_value(&o).unwrap();
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(keys, vec!["Key", "LastModified", "ETag", "Size", "StorageClass"]);

    let full = Object {
        Owner: Some(Owner { ID: "i".into(), DisplayName: "d".into() }),
        UserMetadata: Some(Metadata { Items: vec![MetadataItem { Key: "x".into(), Value: "y".into() }] }),
        UserTags: "t=1".into(),
        Internal: Some(ObjectInternalInfo { K: 4, M: 2 }),
        ..Default::default()
    };
    let v = serde_json::to_value(&full).unwrap();
    assert_eq!(v["UserMetadata"]["x"], "y");
    assert_eq!((v["Internal"]["K"].as_i64(), v["Internal"]["M"].as_i64()), (Some(4), Some(2)));
    assert_eq!((v["Owner"]["ID"].as_str(), v["UserTags"].as_str()), (Some("i"), Some("t=1")));

    let empty_meta = Object { UserMetadata: Some(Metadata::default()), ..Default::default() };
    assert!(serde_json::to_value(&empty_meta).unwrap().get("UserMetadata").is_none(), "an empty metadata map is not emitted");
}

#[test]
fn owner_deserializes_with_missing_fields_defaulted() {
    let o: Owner = serde_json::from_str(r#"{"ID":"abc"}"#).unwrap();
    assert_eq!((o.ID.as_str(), o.DisplayName.as_str()), ("abc", ""));
}

#[test]
fn bucket_serializes_name_and_creation_date() {
    let b = Bucket { Name: "photos".into(), CreationDate: "2024-01-02T03:04:05.000Z".into() };
    assert_eq!(serde_json::to_string(&b).unwrap(), r#"{"Name":"photos","CreationDate":"2024-01-02T03:04:05.000Z"}"#);
}

#[test]
fn error_codes_keep_the_go_iota_numbering_and_names() {
    assert_eq!((ErrNone.0, ErrAccessDenied.0, ErrInternalError.0, ErrNoSuchBucket.0), (0, 1, 7, 34));
    assert_eq!((ErrSlowDown.0, apiErrCodeEnd.0), (333, 334));
    assert_eq!(ErrNone.String(), "None");
    assert_eq!(ErrAccessDenied.String(), "AccessDenied");
    assert_eq!(ErrSlowDown.String(), "SlowDown");
    assert_eq!(apiErrCodeEnd.String(), "apiErrCodeEnd");
}

#[test]
fn error_code_string_of_an_unknown_value_names_the_number() {
    assert_eq!(APIErrorCode(9999).String(), "APIErrorCode(9999)");
    assert_eq!(APIErrorCode(-1).String(), "APIErrorCode(-1)");
}

#[test]
fn every_code_below_the_end_marker_has_a_name_and_a_table_entry_except_none() {
    for n in 1..apiErrCodeEnd.0 {
        let code = APIErrorCode(n);
        assert!(!code.String().starts_with("APIErrorCode("), "code {n} has no stringer name");
        let e = errorCodes.get(&code).unwrap_or_else(|| panic!("code {n} ({}) has no table entry", code.String()));
        assert!(!e.Code.is_empty(), "{}", code.String());
        // as in the Go table, the two heal codes have an empty description (the admin API fills it per request)
        assert_eq!(e.Description.is_empty(), [ErrHealAlreadyRunning, ErrHealOverlappingPaths].contains(&code), "{}", code.String());
        assert!((400..600).contains(&e.HTTPStatusCode), "{} -> {}", code.String(), e.HTTPStatusCode);
    }
    assert!(errorCodes.get(&ErrNone).is_none(), "ErrNone has no entry: a lookup falls back to the internal error");
}

#[test]
fn table_entries_carry_the_s3_codes_and_http_statuses() {
    let e = &errorCodes[&ErrInvalidCopySource];
    assert_eq!((e.Code.as_str(), e.HTTPStatusCode), ("InvalidArgument", 400));
    let e = &errorCodes[&ErrAccessDenied];
    assert_eq!((e.Code.as_str(), e.HTTPStatusCode), ("AccessDenied", 403));
    let e = &errorCodes[&ErrNoSuchBucket];
    assert_eq!((e.Code.as_str(), e.HTTPStatusCode), ("NoSuchBucket", 404));
    let e = &errorCodes[&ErrSlowDown];
    assert_eq!(e.HTTPStatusCode, 503);
}

#[test]
fn lookup_of_an_unknown_code_falls_back_to_the_internal_error() {
    let internal = errorCodes.ToAPIErrWithRegion(ErrInternalError, None, "");
    assert_eq!(internal.Code, "InternalError");
    assert_eq!(errorCodes.ToAPIErrWithRegion(ErrNone, None, ""), internal);
    assert_eq!(errorCodes.ToAPIErrWithRegion(APIErrorCode(9999), None, ""), internal);
}

#[test]
fn lookup_appends_the_error_text_to_the_description() {
    let plain = errorCodes.ToAPIErrWithRegion(ErrBadDigest, None, "");
    let err = anyhow::anyhow!("disk 3 offline");
    let with = errorCodes.ToAPIErrWithRegion(ErrBadDigest, Some(&err), "");
    assert_eq!(with.Description, format!("{} (disk 3 offline)", plain.Description));
    assert_eq!((with.Code, with.HTTPStatusCode), (plain.Code, plain.HTTPStatusCode));
}

#[test]
fn only_the_malformed_authorization_header_names_the_region() {
    let plain = errorCodes.ToAPIErrWithRegion(ErrAuthorizationHeaderMalformed, None, "");
    let named = errorCodes.ToAPIErrWithRegion(ErrAuthorizationHeaderMalformed, None, "eu-west-1");
    assert_ne!(plain.Description, named.Description);
    assert_eq!(named.Description, "The authorization header is malformed; the region is wrong; expecting 'eu-west-1'.");
    let other = errorCodes.ToAPIErrWithRegion(ErrBadDigest, None, "eu-west-1");
    assert_eq!(other, errorCodes.ToAPIErrWithRegion(ErrBadDigest, None, ""));
    // with an error attached the region text replaces the whole description (Go order: err first, then region)
    let err = anyhow::anyhow!("x");
    let both = errorCodes.ToAPIErrWithRegion(ErrAuthorizationHeaderMalformed, Some(&err), "eu-west-1");
    assert_eq!(both.Description, named.Description);
}

#[test]
fn error_response_body_has_the_s3_field_names_and_omits_empty_optionals() {
    let r = APIErrorResponse { Code: "NoSuchKey".into(), Message: "gone".into(), Resource: "/b/o".into(), RequestID: "r1".into(), HostID: "h1".into(), ..Default::default() };
    let v = serde_json::to_value(&r).unwrap();
    let keys: Vec<&str> = v.as_object().unwrap().keys().map(|k| k.as_str()).collect();
    assert_eq!(keys, vec!["Code", "Message", "Resource", "RequestId", "HostId"]);
    let full = APIErrorResponse { Key: "k".into(), BucketName: "b".into(), Region: "r".into(), ActualObjectSize: "5".into(), RangeRequested: "0-1".into(), ..r };
    let v = serde_json::to_value(&full).unwrap();
    for k in ["Key", "BucketName", "Region", "ActualObjectSize", "RangeRequested"] {
        assert!(v.get(k).is_some(), "{k}");
    }
    let back: APIErrorResponse = serde_json::from_value(v).unwrap();
    assert_eq!((back.Code.as_str(), back.RequestID.as_str(), back.BucketName.as_str()), ("NoSuchKey", "r1", "b"));
}

#[test]
fn idp_type_error_description_prints_the_lazy_static_not_the_set() {
    let d = &errorCodes[&ErrAdminConfigInvalidIDPType].Description;
    assert!(d.starts_with("Invalid IDP configuration type - must be one of "));
    // BUG (pinned, behaviour kept by the relocation): the text is built with `{:?}` of the lazy static itself, so a client
    // sees the debug form of the not yet initialised `Lazy` instead of Go's `map[ldap:{} openid:{}]`. The fix is to
    // format the set (`**ValidIDPConfigTypes`); then this assertion changes to the two type names.
    assert!(d.ends_with(r#"Lazy { cell: OnceCell(Uninit), init: ".." }"#), "{d}");
}
