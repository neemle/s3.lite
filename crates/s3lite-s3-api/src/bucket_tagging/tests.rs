//! Bucket tagging: the document a client may store on a bucket, what is read back, and the removal of the tags.

use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use s3s::S3ErrorCode;
use std::sync::Arc;

/// The request of a tagging operation over a process state where the bucket exists and the bucket metadata system is
/// the double; the test keeps the double it passed.
fn asked<T>(api: &str, method: http::Method, uri: &str, input: T, access: ScriptPolicy, meta: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
    let script = ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() };
    let (request, _objects, meta) = request_with_metadata(api, ("bucket", ""), method, uri, headers(&[]), input, script, access, meta);
    (request, meta)
}

/// One tag of a request document.
fn tag(key: &str, value: &str) -> Tag {
    Tag { key: Some(key.to_string()), value: Some(value.to_string()) }
}

/// The document of a PutBucketTagging over the given tags.
fn put(tags: Vec<Tag>) -> PutBucketTaggingInput {
    PutBucketTaggingInput { bucket: "bucket".to_string(), tagging: Tagging { tag_set: tags }, expected_bucket_owner: None, checksum_algorithm: None, content_md5: None }
}

#[test]
fn the_tags_of_a_request_are_stored_as_the_document_of_the_bucket() {
    let (request, meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(vec![tag("env", "prod"), tag("team", "core")]), ScriptPolicy::default(), ScriptMetadata::default());
    s3lite_rt::block_on(Adapter.put_bucket_tagging(request)).expect("a valid tag set is stored");
    assert_eq!(*meta.calls.lock(), vec!["update bucket tagging.xml".to_string()]);
    let written = meta.written.lock();
    assert_eq!((written[0].0.as_str(), written[0].1.as_str()), ("bucket", BUCKET_TAGGING_CONFIG), "the tags of a bucket are stored under its own config file");
    let document = String::from_utf8(written[0].2.clone()).expect("the stored document is text");
    assert!(document.contains("env") && document.contains("prod") && document.contains("team") && document.contains("core"), "both tags are in the stored document: {document}");
}

#[test]
fn a_request_without_any_tag_stores_an_empty_tag_set() {
    let (request, meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(Vec::new()), ScriptPolicy::default(), ScriptMetadata::default());
    s3lite_rt::block_on(put_bucket_tagging(request)).expect("an empty tag set is a valid document");
    let written = meta.written.lock();
    assert_eq!(written.len(), 1);
    let document = String::from_utf8(written[0].2.clone()).expect("the stored document is text");
    assert!(!document.contains("<Tag>"), "an empty tag set stores no tag: {document}");
}

#[test]
fn more_tags_than_a_bucket_may_carry_are_refused_as_malformed() {
    let many = (0..51).map(|index| tag(&format!("key{index}"), "value")).collect();
    let (request, meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(many), ScriptPolicy::default(), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_tagging(request)).expect_err("a bucket carries at most 50 tags");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert!(meta.calls.lock().is_empty(), "the document is checked before the metadata system is asked");
}

#[test]
fn a_tag_without_a_key_is_refused_as_malformed() {
    let (request, meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(vec![Tag { key: None, value: Some("prod".to_string()) }]), ScriptPolicy::default(), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_tagging(request)).expect_err("a tag without a key tags nothing");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert!(meta.calls.lock().is_empty());
}

#[test]
fn a_tag_with_an_empty_value_is_a_tag_of_an_empty_value() {
    let (request, meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(vec![tag("env", "")]), ScriptPolicy::default(), ScriptMetadata::default());
    s3lite_rt::block_on(put_bucket_tagging(request)).expect("only the key of a tag has to be non-empty");
    assert_eq!(meta.written.lock().len(), 1, "the tag of an empty value is stored anyway");
}

#[test]
fn two_tags_of_the_same_key_are_refused_as_malformed() {
    let (request, meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(vec![tag("env", "prod"), tag("env", "test")]), ScriptPolicy::default(), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_tagging(request)).expect_err("a bucket cannot carry two tags of one key");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert!(meta.calls.lock().is_empty());
}

#[test]
fn a_tag_key_of_a_character_no_tag_may_use_is_refused_as_malformed() {
    let (request, meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(vec![tag("env*prod", "value")]), ScriptPolicy::default(), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_tagging(request)).expect_err("a tag key holds letters, digits and a few marks");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert!(meta.calls.lock().is_empty());
}

#[test]
fn tagging_a_bucket_that_is_not_there_is_answered_before_the_caller_is_checked() {
    let (request, _objects, _meta) = request_with_metadata("PutBucketTagging", ("bucket", ""), http::Method::PUT, "/bucket?tagging", headers(&[]), put(vec![tag("env", "prod")]), ScriptedObjects::default(), ScriptPolicy::default(), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_tagging(request)).expect_err("there is nothing to tag on a bucket that does not exist");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[test]
fn a_caller_that_may_not_tag_a_bucket_stores_nothing() {
    let access = ScriptPolicy { allow: false, ..Default::default() };
    let (request, meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(vec![tag("env", "prod")]), access, ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_tagging(request)).expect_err("tagging a bucket is an action of its own");
    assert_eq!(error.code(), from_code(ERR_ACCESS_DENIED).code());
    assert!(meta.calls.lock().is_empty(), "a refused caller never reaches the metadata system");
}

#[test]
fn a_refusal_of_the_metadata_system_is_an_internal_error() {
    let meta = ScriptMetadata { fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, _meta) = asked("PutBucketTagging", http::Method::PUT, "/bucket?tagging", put(vec![tag("env", "prod")]), ScriptPolicy::default(), meta);
    let error = s3lite_rt::block_on(put_bucket_tagging(request)).expect_err("tags cannot be stored without the metadata system");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[test]
fn the_stored_tags_are_answered_tag_by_tag() {
    let meta = ScriptMetadata { tags: Some(Tags { tag_set: TagSet { tags: vec![StoredTag { key: "env".to_string(), value: "prod".to_string() }, StoredTag { key: "team".to_string(), value: "core".to_string() }], is_object: false } }), ..Default::default() };
    let (request, meta) = asked("GetBucketTagging", http::Method::GET, "/bucket?tagging", GetBucketTaggingInput { bucket: "bucket".to_string(), ..Default::default() }, ScriptPolicy::default(), meta);
    let answer = s3lite_rt::block_on(Adapter.get_bucket_tagging(request)).expect("a bucket with tags answers them");
    let tags = answer.output.tag_set;
    assert_eq!(tags.len(), 2, "both stored tags are answered");
    assert_eq!((tags[0].key.as_deref(), tags[0].value.as_deref()), (Some("env"), Some("prod")), "the answer keeps the key and the value of each tag");
    assert_eq!((tags[1].key.as_deref(), tags[1].value.as_deref()), (Some("team"), Some("core")));
    assert_eq!(*meta.calls.lock(), vec!["get_tagging_config".to_string()]);
}

#[test]
fn a_bucket_without_stored_tags_is_an_internal_error() {
    let (request, meta) = asked("GetBucketTagging", http::Method::GET, "/bucket?tagging", GetBucketTaggingInput { bucket: "bucket".to_string(), ..Default::default() }, ScriptPolicy::default(), ScriptMetadata::default());
    let error = s3lite_rt::block_on(get_bucket_tagging(request)).expect_err("the metadata system has no tag document to answer");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(*meta.calls.lock(), vec!["get_tagging_config".to_string()]);
}

#[test]
fn deleting_the_tags_records_the_removal_of_their_document() {
    let (request, meta) = asked("DeleteBucketTagging", http::Method::DELETE, "/bucket?tagging", DeleteBucketTaggingInput { bucket: "bucket".to_string(), ..Default::default() }, ScriptPolicy::default(), ScriptMetadata::default());
    s3lite_rt::block_on(Adapter.delete_bucket_tagging(request)).expect("stored tags can be removed");
    assert_eq!(*meta.calls.lock(), vec!["delete bucket tagging.xml".to_string()]);
    let written = meta.written.lock();
    assert_eq!((written[0].0.as_str(), written[0].1.as_str()), ("bucket", BUCKET_TAGGING_CONFIG));
    assert!(written[0].2.is_empty(), "a removal stores no document");
}

#[test]
fn a_failed_tag_delete_is_an_internal_error() {
    let meta = ScriptMetadata { fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, _meta) = asked("DeleteBucketTagging", http::Method::DELETE, "/bucket?tagging", DeleteBucketTaggingInput { bucket: "bucket".to_string(), ..Default::default() }, ScriptPolicy::default(), meta);
    let error = s3lite_rt::block_on(delete_bucket_tagging(request)).expect_err("tags cannot be removed without the metadata system");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}
