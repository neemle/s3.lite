//! The bucket policy operations: the shape a document must have to be stored, what a stored policy is answered as,
//! and when a bucket counts as public.

use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::errors::from_code;
use s3lite_types::cmd::BucketInfo;
use s3s::S3ErrorCode;
use std::sync::Arc;

/// A policy that lets an anonymous caller read the bucket: it names the bucket of the request, which is what the
/// parser of a bucket policy checks.
const ANONYMOUS_READ: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:ListBucket","s3:GetObject"],"Resource":["arn:aws:s3:::bucket","arn:aws:s3:::bucket/*"]}]}"#;

/// The request of a policy operation over a process state where the bucket exists and the bucket metadata system is
/// the double; the test keeps the double it passed.
fn asked<T>(api: &str, method: http::Method, uri: &str, input: T, meta: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
    asked_with(api, method, uri, input, ScriptPolicy::default(), ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() }, meta)
}

/// The same request for a bucket the object layer does not know.
fn missing_bucket<T>(api: &str, method: http::Method, uri: &str, input: T, meta: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
    asked_with(api, method, uri, input, ScriptPolicy::default(), ScriptedObjects::default(), meta)
}

fn asked_with<T>(api: &str, method: http::Method, uri: &str, input: T, access: ScriptPolicy, script: ScriptedObjects, meta: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
    let (request, _objects, meta) = request_with_metadata(api, ("bucket", ""), method, uri, headers(&[]), input, script, access, meta);
    (request, meta)
}

/// The input of a PutBucketPolicy over the given document.
fn put(policy: &str) -> PutBucketPolicyInput {
    PutBucketPolicyInput { bucket: "bucket".to_string(), policy: policy.to_string(), ..Default::default() }
}

#[test]
fn a_valid_policy_is_stored_as_a_document_that_says_the_same_again() {
    let (request, meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(ANONYMOUS_READ), ScriptMetadata::default());
    s3lite_rt::block_on(Adapter.put_bucket_policy(request)).expect("a policy for the right bucket is stored");
    let written = meta.written.lock();
    assert_eq!(written.len(), 1, "the document is written exactly once");
    assert_eq!((written[0].0.as_str(), written[0].1.as_str()), ("bucket", BUCKET_POLICY_CONFIG), "the policy of a bucket is stored under its own config file");
    let given = parse_bucket_policy_strict_bytes(ANONYMOUS_READ.as_bytes(), "bucket").expect("the document of the request is a policy");
    let stored = parse_bucket_policy_strict_bytes(&written[0].2, "bucket").expect("what was stored is a policy again");
    assert!(stored.equals(&given), "the stored document says the same as the one that was sent");
    assert!(!written[0].2.is_empty(), "a policy with a statement is stored as its own text");
    assert_eq!(*meta.calls.lock(), vec!["update_and_parse_metadata bucket policy.json".to_string()]);
}

#[test]
fn a_policy_without_a_version_is_refused_and_never_stored() {
    let document = r#"{"Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::bucket"]}]}"#;
    let (request, meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(document), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_policy(request)).expect_err("a policy has to name the version it follows");
    assert_eq!(error.code(), from_code(ERR_POLICY_INVALID_VERSION).code());
    assert!(meta.written.lock().is_empty(), "a refused version never reaches the store");
}

#[test]
fn an_empty_policy_is_answered_as_a_missing_body() {
    let (request, meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(""), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_policy(request)).expect_err("an empty document is not a policy");
    assert_eq!(error.code(), from_code(ERR_MISSING_CONTENT_LENGTH).code());
    assert!(meta.calls.lock().is_empty(), "the size of the document is checked before the store is touched");
}

#[test]
fn a_policy_bigger_than_the_limit_is_refused_before_it_is_parsed() {
    let document = format!(
        r#"{{"Version":"2012-10-17","Statement":[{{"Effect":"Allow","Principal":{{"AWS":["*"]}},"Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::bucket"],"Sid":"{}"}}]}}"#,
        "x".repeat(MAX_BUCKET_POLICY_SIZE as usize),
    );
    assert!(document.len() as i64 > MAX_BUCKET_POLICY_SIZE, "the document is over the limit of a bucket policy");
    let (request, meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(&document), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_policy(request)).expect_err("a policy over the limit cannot be stored");
    assert_eq!(error.code(), from_code(ERR_POLICY_TOO_LARGE).code());
    assert!(meta.calls.lock().is_empty(), "an oversized document is refused before anything is written");
}

#[test]
fn a_document_that_is_not_a_json_object_is_malformed() {
    let (request, meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put("s3:ListBucket=*"), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_policy(request)).expect_err("a policy is a JSON object");
    assert_eq!(error.code().as_str(), "MalformedPolicy", "the parser of the policy names its own code");
    assert!(meta.calls.lock().is_empty());
}

#[test]
fn a_version_this_server_does_not_know_is_malformed() {
    let document = ANONYMOUS_READ.replace("2012-10-17", "2008-10-17");
    let (request, _meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(&document), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_policy(request)).expect_err("only the current policy version is understood");
    assert_eq!(error.code().as_str(), "MalformedPolicy");
}

#[test]
fn a_policy_that_denies_the_bucket_of_another_name_is_malformed() {
    let document = ANONYMOUS_READ.replace("arn:aws:s3:::bucket", "arn:aws:s3:::other");
    let (request, _meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(&document), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_policy(request)).expect_err("a bucket policy may only speak about its own bucket");
    assert_eq!(error.code().as_str(), "MalformedPolicy");
}

#[test]
fn a_policy_with_a_version_and_no_statement_stores_an_empty_document() {
    let (request, meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(r#"{"Version":"2012-10-17"}"#), ScriptMetadata::default());
    s3lite_rt::block_on(put_bucket_policy(request)).expect("a document with a version and no statement is a policy this server accepts");
    let written = meta.written.lock();
    assert_eq!(written.len(), 1);
    assert!(written[0].2.is_empty(), "a policy with no statement has nothing to canonicalise, so an empty document is stored");
}

#[test]
fn a_refusal_of_the_metadata_system_is_an_internal_error_and_writes_nothing() {
    let meta = ScriptMetadata { fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, meta) = asked("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(ANONYMOUS_READ), meta);
    let error = s3lite_rt::block_on(put_bucket_policy(request)).expect_err("a policy cannot be stored without the metadata system");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(error.request_id().as_deref(), Some("req-9"));
    assert!(meta.written.lock().is_empty());
}

#[test]
fn a_policy_write_for_a_bucket_that_is_not_there_stops_at_the_bucket_check() {
    let (request, meta) = missing_bucket("PutBucketPolicy", http::Method::PUT, "/bucket?policy", put(ANONYMOUS_READ), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_bucket_policy(request)).expect_err("there is no policy for a bucket that does not exist");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(meta.calls.lock().is_empty(), "the bucket is checked before its policy is even read");
}

#[test]
fn deleting_a_policy_records_the_removal_of_its_document() {
    let (request, meta) = asked("DeleteBucketPolicy", http::Method::DELETE, "/bucket?policy", DeleteBucketPolicyInput { bucket: "bucket".to_string(), ..Default::default() }, ScriptMetadata::default());
    s3lite_rt::block_on(Adapter.delete_bucket_policy(request)).expect("a stored policy can be removed");
    assert_eq!(*meta.calls.lock(), vec!["delete bucket policy.json".to_string()]);
    let written = meta.written.lock();
    assert_eq!(written.len(), 1);
    assert_eq!((written[0].0.as_str(), written[0].1.as_str()), ("bucket", BUCKET_POLICY_CONFIG));
    assert!(written[0].2.is_empty(), "a removal stores no document");
}

#[test]
fn a_failed_policy_delete_is_an_internal_error() {
    let meta = ScriptMetadata { fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, _meta) = asked("DeleteBucketPolicy", http::Method::DELETE, "/bucket?policy", DeleteBucketPolicyInput { bucket: "bucket".to_string(), ..Default::default() }, meta);
    let error = s3lite_rt::block_on(delete_bucket_policy(request)).expect_err("a policy cannot be removed without the metadata system");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[test]
fn the_stored_policy_is_answered_as_json() {
    let given = parse_bucket_policy_strict_bytes(ANONYMOUS_READ.as_bytes(), "bucket").expect("the document of the request is a policy");
    let access = ScriptPolicy { document: Some(given.clone()), ..Default::default() };
    let (request, _meta) = asked_with("GetBucketPolicy", http::Method::GET, "/bucket?policy", GetBucketPolicyInput { bucket: "bucket".to_string(), ..Default::default() }, access, ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() }, ScriptMetadata::default());
    let answer = s3lite_rt::block_on(Adapter.get_bucket_policy(request)).expect("a stored policy is answered");
    assert_eq!(answer.headers.get(CONTENT_TYPE).and_then(|value| value.to_str().ok()), Some("application/json"), "the document travels as JSON");
    let document = answer.output.policy.expect("the answer carries the document");
    let back = parse_bucket_policy_strict_bytes(document.as_bytes(), "bucket").expect("the answer is a policy again");
    assert!(back.equals(&given), "the answered document says the same as the stored one");
}

#[test]
fn a_bucket_without_a_stored_policy_is_an_internal_error() {
    let (request, _meta) = asked("GetBucketPolicy", http::Method::GET, "/bucket?policy", GetBucketPolicyInput { bucket: "bucket".to_string(), ..Default::default() }, ScriptMetadata::default());
    let error = s3lite_rt::block_on(get_bucket_policy(request)).expect_err("the policy system has nothing to answer");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[test]
fn a_bucket_is_public_when_anonymous_may_list_and_put_it() {
    let access = ScriptPolicy::default();
    let calls = access.calls.clone();
    let (request, _meta) = asked_with("GetBucketPolicyStatus", http::Method::GET, "/bucket?policyStatus", GetBucketPolicyStatusInput { bucket: "bucket".to_string(), ..Default::default() }, access, ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() }, ScriptMetadata::default());
    let answer = s3lite_rt::block_on(Adapter.get_bucket_policy_status(request)).expect("the public verdict is always answerable");
    assert_eq!(answer.output.policy_status.expect("the answer carries its status").is_public, Some(true));
    assert_eq!(calls.lock().len(), 2, "public means both an anonymous list and an anonymous put");
}

#[test]
fn a_bucket_is_not_public_when_anonymous_may_list_but_not_put_it() {
    let access = ScriptPolicy { only: Some(vec![policy::LIST_BUCKET_ACTION]), ..Default::default() };
    let calls = access.calls.clone();
    let (request, _meta) = asked_with("GetBucketPolicyStatus", http::Method::GET, "/bucket?policyStatus", GetBucketPolicyStatusInput { bucket: "bucket".to_string(), ..Default::default() }, access, ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() }, ScriptMetadata::default());
    let answer = s3lite_rt::block_on(get_bucket_policy_status(request)).expect("the public verdict is always answerable");
    assert_eq!(answer.output.policy_status.expect("the answer carries its status").is_public, Some(false));
    assert_eq!(calls.lock().len(), 2, "the put is still asked about once the list is allowed");
}

#[test]
fn a_bucket_is_not_public_when_anonymous_may_do_nothing() {
    let access = ScriptPolicy { allow: false, ..Default::default() };
    let calls = access.calls.clone();
    let (request, _meta) = asked_with("GetBucketPolicyStatus", http::Method::GET, "/bucket?policyStatus", GetBucketPolicyStatusInput { bucket: "bucket".to_string(), ..Default::default() }, access, ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() }, ScriptMetadata::default());
    let answer = s3lite_rt::block_on(get_bucket_policy_status(request)).expect("the public verdict is always answerable");
    assert_eq!(answer.output.policy_status.expect("the answer carries its status").is_public, Some(false));
    assert_eq!(calls.lock().len(), 2, "the verdict of the list does not skip the question about the put");
}

#[tokio::test]
async fn a_missing_bucket_has_no_policy_status_to_disclose() {
    use s3lite_types::cmd::BucketNotFound;

    let access = ScriptPolicy::default();
    let calls = access.calls.clone();
    let (request, _) = asked_with(
        "GetBucketPolicyStatus", http::Method::GET, "/bucket?policyStatus",
        GetBucketPolicyStatusInput { bucket: "bucket".into(), ..Default::default() },
        access,
        ScriptedObjects {
            bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into())),
            ..Default::default()
        },
        ScriptMetadata::default(),
    );

    let error = Adapter.get_bucket_policy_status(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchBucket);
    assert!(calls.lock().is_empty());
}
