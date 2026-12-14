//! ListObjects (version 1) driven through the handler: the marker pages the listing, every entry carries the owner,
//! a url listing encodes every name it shows, and a failure of the object layer is answered as an S3 error.
use super::*;
use crate::reply::XmlDocument;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use crate::errors::from_code;
use s3lite_services::cmd::{GLOBAL_SRV_DEFAULT_OWNER_ID, GLOBAL_SRV_DEFAULT_STORAGE_CLASS, MAX_OBJECT_LIST};
use s3lite_time::Timestamp;
use s3lite_types::cmd::{BucketInfo, ObjectInfo};
use s3lite_types::reloc::api_errors::{ERR_INVALID_MAX_KEYS, ERR_NOT_IMPLEMENTED};
use s3s::dto::EncodingType;
use s3s::{S3ErrorCode, S3Result};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

fn epoch(secs: u64) -> s3s::dto::Timestamp {
    s3s::dto::Timestamp::from(SystemTime::UNIX_EPOCH + Duration::from_secs(secs))
}

fn input(prefix: Option<&str>, marker: Option<&str>, delimiter: Option<&str>, max_keys: Option<i32>) -> ListObjectsInput {
    ListObjectsInput {
        bucket: "bucket".to_string(),
        prefix: prefix.map(str::to_string),
        marker: marker.map(str::to_string),
        delimiter: delimiter.map(str::to_string),
        max_keys,
        ..Default::default()
    }
}

/// The request of a url listing: the encoding is part of the input the handler reads, never of the uri it is given.
fn encoded() -> ListObjectsInput {
    ListObjectsInput { encoding_type: Some(EncodingType::from("url".to_string())), ..input(Some("a b/"), Some("a b/1"), Some("/"), None) }
}

/// One page from the scripted layer: a stored key, a nameless placeholder and a common prefix.
fn page() -> ListObjectsInfo {
    ListObjectsInfo {
        is_truncated: true,
        next_marker: "b/2".to_string(),
        objects: vec![
            ObjectInfo {
                name: "a/1".to_string(),
                size: 3,
                e_tag: "5b3c2a8".to_string(),
                mod_time: Timestamp::from_unix(1_700_000_000, 0).expect("an instant in range"),
                ..Default::default()
            },
            ObjectInfo { name: String::new(), ..Default::default() },
        ],
        prefixes: vec!["b/".to_string()],
    }
}

/// The answer of the handler plus the layer it talked to, so a test can check both the document and the call.
fn list(i: ListObjectsInput, script: ScriptedObjects) -> (S3Result<ListObjectsOutput>, Arc<ScriptedObjects>) {
    let (request, objects) = request("ListObjects", ("bucket", ""), http::Method::GET, "/bucket?list-type=1", headers(&[]), i, script);
    (s3lite_rt::block_on(Adapter.list_objects(request)).map(|response| response.output), objects)
}

fn scripted() -> ScriptedObjects {
    ScriptedObjects { bucket: Some(BucketInfo::default()), listing: page(), ..Default::default() }
}

#[test]
fn a_plain_page_shows_the_keys_the_owner_and_the_next_marker() {
    let (answer, _) = list(input(None, None, None, None), scripted());
    let out = answer.expect("a bare listing is a valid request");
    assert_eq!(out.name.as_deref(), Some("bucket"));
    assert_eq!((out.prefix.as_deref(), out.marker.as_deref()), (Some(""), Some("")), "an unpaged listing echoes empty names");
    assert_eq!(out.next_marker.as_deref(), Some("b/2"), "v1 always answers the next marker");
    assert_eq!(out.is_truncated, Some(true));
    assert_eq!(out.max_keys, Some(MAX_OBJECT_LIST as i32));
    assert_eq!(out.encoding_type, None, "a plain listing does not name an encoding");
    let contents = out.contents.expect("a listing always answers its contents");
    assert_eq!(contents.len(), 1, "the nameless placeholder of the layer is not a key");
    let shown = &contents[0];
    assert_eq!(shown.key.as_deref(), Some("a/1"));
    assert_eq!(shown.size, Some(3));
    assert_eq!(shown.last_modified, Some(epoch(1_700_000_000)));
    assert_eq!(shown.e_tag.as_ref().and_then(|tag| tag.as_strong()), Some("5b3c2a8"), "a stored etag is shown as a strong validator");
    assert_eq!(shown.storage_class.as_ref().map(|class| class.as_str()), Some(GLOBAL_SRV_DEFAULT_STORAGE_CLASS));
    assert_eq!(shown.owner.as_ref().and_then(|who| who.id.clone()).as_deref(), Some(GLOBAL_SRV_DEFAULT_OWNER_ID), "v1 always shows the owner");
    let prefixes = out.common_prefixes.expect("a listing always answers its prefixes");
    assert_eq!(prefixes.iter().map(|group| group.prefix.as_deref().unwrap_or_default()).collect::<Vec<_>>(), vec!["b/"]);
}

#[test]
fn the_marker_and_the_limit_of_the_request_reach_the_object_layer() {
    let mut script = ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() };
    script.listing.next_marker = String::new();
    let (answer, layer) = list(input(Some("a/"), Some("a/1"), Some("/"), Some(5)), script);
    let out = answer.expect("a paged listing is a valid request");
    assert_eq!((out.prefix.as_deref(), out.marker.as_deref(), out.delimiter.as_deref()), (Some("a/"), Some("a/1"), Some("/")));
    assert_eq!(out.max_keys, Some(5));
    assert_eq!(out.next_marker, None, "a page with no next marker does not answer one");
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket", "list_objects a/ a/1 5"], "the layer gets the marker and the limit as the client sent them");
}

#[test]
fn a_url_listing_encodes_every_name_it_shows() {
    let mut script = scripted();
    script.listing.objects[0].name = "a b/1+2".to_string();
    script.listing.prefixes = vec!["c d/".to_string()];
    script.listing.next_marker = "e f".to_string();
    let (answer, _) = list(encoded(), script);
    let out = answer.expect("an encoded listing is a valid request");
    assert_eq!(out.encoding_type.map(|kind| kind.as_str().to_string()), Some("url".to_string()));
    assert_eq!(out.contents.expect("the page is there")[0].key.as_deref(), Some("a+b/1%2B2"), "a plus in a key is escaped, so the encoding round-trips");
    assert_eq!(out.common_prefixes.expect("the prefixes are there")[0].prefix.as_deref(), Some("c+d/"));
    assert_eq!((out.prefix.as_deref(), out.marker.as_deref(), out.next_marker.as_deref()), (Some("a+b/"), Some("a+b/1"), Some("e+f")));
}

#[test]
fn a_marker_outside_the_prefix_is_refused_before_the_layer_is_asked() {
    let (answer, layer) = list(input(Some("a/"), Some("b/1"), None, None), scripted());
    let error = answer.expect_err("the listing cannot page out of the prefix");
    assert_eq!(error.code(), from_code(ERR_NOT_IMPLEMENTED).code());
    assert!(layer.asked().is_empty(), "the request never reached the object layer");
}

#[test]
fn a_negative_limit_is_refused_before_the_layer_is_asked() {
    let (answer, layer) = list(input(None, None, None, Some(-1)), scripted());
    let error = answer.expect_err("a negative page limit is no limit");
    assert_eq!(error.code(), from_code(ERR_INVALID_MAX_KEYS).code());
    assert!(layer.asked().is_empty(), "the limit is refused before the layer is asked");
}

#[test]
fn a_failure_of_the_object_layer_is_answered_as_an_s3_error_and_names_the_request() {
    let mut script = scripted();
    script.listing_fail = Some("the drives are down".to_string());
    let (answer, layer) = list(input(None, None, None, None), script);
    let error = answer.expect_err("the layer refused the listing");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(error.request_id().as_deref(), Some("req-9"), "the answer carries the id of the request the context was built with");
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket", "list_objects   1000"], "the layer was asked with no prefix, no marker and the default limit");
}

#[test]
fn a_listing_of_a_bucket_that_is_not_there_answers_no_such_bucket() {
    use s3lite_types::cmd::BucketNotFound;

    let missing = ScriptedObjects {
        bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into())),
        listing: page(),
        ..Default::default()
    };
    let (answer, layer) = list(input(None, None, None, None), missing);

    let error = answer.expect_err("a bucket that is not there is not an empty page");
    assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
    assert_eq!(layer.asked(), ["get_bucket_info bucket"], "the keys of a bucket that is not there were never asked for");
}

/// The document an answer carries in place of the one s3s writes, when it does.
fn own_document(script: ScriptedObjects) -> Option<String> {
    let (request, _) = request("ListObjects", ("bucket", ""), http::Method::GET, "/bucket?list-type=1", headers(&[]), input(None, None, None, None), script);
    let response = s3lite_rt::block_on(Adapter.list_objects(request)).expect("a bare listing is a valid request");
    response.extensions.get::<XmlDocument>().map(|XmlDocument(document)| String::from_utf8(document.clone()).expect("the document is UTF-8"))
}

#[test]
fn an_entry_with_no_entity_tag_carries_an_empty_element() {
    let mut script = scripted();
    script.listing.objects[0].e_tag = String::new();

    let document = own_document(script).expect("s3s would leave the element out");

    assert!(document.contains("<ETag></ETag>"), "{document}");
    assert!(!document.contains("<ETag>\""), "an object with no tag has no quotes either: {document}");
}

#[test]
fn a_listing_whose_entries_all_have_a_tag_is_written_by_s3s() {
    assert_eq!(own_document(scripted()), None);
}
