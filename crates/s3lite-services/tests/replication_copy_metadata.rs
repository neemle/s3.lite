//! The metadata-only replication request (tag update, CopyObject REPLACE) is a CopyObject with every header taken
//! from `getCopyObjMetadata`. The object keeps its headers in lower case (`content-type`), the replication code adds
//! the canonical spellings: HTTP header names are case-insensitive, so two spellings go out as two values and the
//! target refuses the request with `duplicate header: content-type`.
#![allow(non_snake_case)]
use std::collections::HashMap;
use s3lite_services::cmd::*;
use s3lite_types::cmd::ObjectInfo;

fn tagged_object() -> ObjectInfo {
    let user: HashMap<String, String> = [
        ("content-type", "text/plain"),
        ("content-encoding", "identity"),
        ("x-amz-storage-class", "STANDARD"),
        ("x-amz-meta-color", "blue"),
        ("X-Amz-Meta-Size", "big"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    ObjectInfo {
        Name: "meta".into(),
        ContentType: "text/plain".into(),
        ContentEncoding: "identity".into(),
        StorageClass: "STANDARD".into(),
        UserTags: "a=b".into(),
        ETag: "abc".into(),
        UserDefined: user,
        ..Default::default()
    }
}

fn assert_unique_headers(meta: &HashMap<String, String>) {
    let mut seen: HashMap<String, &str> = HashMap::new();
    for k in meta.keys() {
        let prev = seen.insert(k.to_ascii_lowercase(), k);
        assert!(prev.is_none(), "header {k} is spelled twice ({prev:?}): the request would carry it twice");
    }
}

#[test]
fn a_metadata_replication_request_names_every_header_once() {
    let meta = getCopyObjMetadata(&tagged_object(), "");
    assert_unique_headers(&meta);
    assert_eq!(meta.get("Content-Type").map(String::as_str), Some("text/plain"));
    assert_eq!(meta.get("Content-Encoding").map(String::as_str), Some("identity"));
    assert_eq!(meta.get("x-amz-meta-color").map(String::as_str), Some("blue"));
}

#[test]
fn the_object_content_type_wins_over_a_stored_spelling() {
    let mut oi = tagged_object();
    oi.UserDefined.insert("content-type".into(), "stale/type".into());
    let meta = getCopyObjMetadata(&oi, "");
    assert_unique_headers(&meta);
    assert_eq!(meta.get("Content-Type").map(String::as_str), Some("text/plain"));
}

#[test]
fn a_stored_content_type_survives_when_the_object_info_has_none() {
    let mut oi = tagged_object();
    oi.ContentType.clear();
    let meta = getCopyObjMetadata(&oi, "");
    assert_unique_headers(&meta);
    assert_eq!(meta.get("content-type").map(String::as_str), Some("text/plain"));
}

#[test]
fn the_target_storage_class_replaces_the_stored_one_once() {
    let meta = getCopyObjMetadata(&tagged_object(), "REDUCED_REDUNDANCY");
    assert_unique_headers(&meta);
}
