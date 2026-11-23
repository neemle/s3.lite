//! The metadata-only replication request (tag update, CopyObject REPLACE) is a CopyObject with every header taken
//! from `getCopyObjMetadata`. The object keeps its headers in lower case (`content-type`), the replication code adds
//! the canonical spellings: HTTP header names are case-insensitive, so two spellings go out as two values and the
//! target refuses the request with `duplicate header: content-type`.
use std::collections::HashMap;
use s3lite_replication::bucket_replication::get_copy_obj_metadata;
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
    .map(|(k, value)| (k.to_string(), value.to_string()))
    .collect();
    ObjectInfo {
        name: "meta".into(),
        content_type: "text/plain".into(),
        content_encoding: "identity".into(),
        storage_class: "STANDARD".into(),
        user_tags: "a=b".into(),
        e_tag: "abc".into(),
        user_defined: user,
        ..Default::default()
    }
}

fn assert_unique_headers(metadata: &HashMap<String, String>) {
    let mut seen: HashMap<String, &str> = HashMap::new();
    for k in metadata.keys() {
        let previous = seen.insert(k.to_ascii_lowercase(), k);
        assert!(previous.is_none(), "header {k} is spelled twice ({previous:?}): the request would carry it twice");
    }
}

#[test]
fn a_metadata_replication_request_names_every_header_once() {
    let metadata = get_copy_obj_metadata(&tagged_object(), "");
    assert_unique_headers(&metadata);
    assert_eq!(metadata.get("Content-Type").map(String::as_str), Some("text/plain"));
    assert_eq!(metadata.get("Content-Encoding").map(String::as_str), Some("identity"));
    assert_eq!(metadata.get("x-amz-meta-color").map(String::as_str), Some("blue"));
}

#[test]
fn the_object_content_type_wins_over_a_stored_spelling() {
    let mut object_info = tagged_object();
    object_info.user_defined.insert("content-type".into(), "stale/type".into());
    let metadata = get_copy_obj_metadata(&object_info, "");
    assert_unique_headers(&metadata);
    assert_eq!(metadata.get("Content-Type").map(String::as_str), Some("text/plain"));
}

#[test]
fn a_stored_content_type_survives_when_the_object_info_has_none() {
    let mut object_info = tagged_object();
    object_info.content_type.clear();
    let metadata = get_copy_obj_metadata(&object_info, "");
    assert_unique_headers(&metadata);
    assert_eq!(metadata.get("content-type").map(String::as_str), Some("text/plain"));
}

#[test]
fn the_target_storage_class_replaces_the_stored_one_once() {
    let metadata = get_copy_obj_metadata(&tagged_object(), "REDUCED_REDUNDANCY");
    assert_unique_headers(&metadata);
}
