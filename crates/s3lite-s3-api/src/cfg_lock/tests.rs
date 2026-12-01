//! The object lock configuration of a bucket: what a request may store on it, and what a stored configuration is
//! answered as.

use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptMetadata, ScriptPolicy, ScriptedObjects, headers, request_with_metadata};
use crate::errors::from_code;
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::api_errors::ERR_MALFORMED_XML;
use s3s::dto::ObjectLockEnabled;
use s3s::S3ErrorCode;
use std::sync::Arc;

/// The request of an object lock operation over a process state where the bucket exists and the bucket metadata
/// system is the double; the test keeps the double it passed.
fn asked<T>(api: &str, method: http::Method, uri: &str, input: T, meta: ScriptMetadata) -> (S3Request<T>, Arc<ScriptMetadata>) {
    let script = ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() };
    let (request, _objects, meta) = request_with_metadata(api, ("bucket", ""), method, uri, headers(&[]), input, script, ScriptPolicy::default(), meta);
    (request, meta)
}

/// The input of a PutObjectLockConfiguration over the given configuration.
fn put(configuration: Option<ObjectLockConfiguration>) -> PutObjectLockConfigurationInput {
    PutObjectLockConfigurationInput {
        bucket: "bucket".to_string(),
        checksum_algorithm: None,
        content_md5: None,
        expected_bucket_owner: None,
        object_lock_configuration: configuration,
        request_payer: None,
        token: None,
    }
}

/// A configuration document that enables object lock without a default retention rule.
fn enabled() -> ObjectLockConfiguration {
    ObjectLockConfiguration { object_lock_enabled: Some(ObjectLockEnabled::from_static(ObjectLockEnabled::ENABLED)), rule: None }
}

#[test]
fn a_request_without_a_configuration_is_refused_as_malformed() {
    let (request, meta) = asked("PutObjectLockConfiguration", http::Method::PUT, "/bucket?object-lock", put(None), ScriptMetadata::default());
    let error = s3lite_rt::block_on(Adapter.put_object_lock_configuration(request)).expect_err("an empty body carries no configuration");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert!(meta.calls.lock().is_empty(), "the body is read before the bucket is asked about");
}

#[test]
fn a_configuration_that_does_not_enable_object_lock_is_an_invalid_argument() {
    let document = ObjectLockConfiguration { object_lock_enabled: Some(ObjectLockEnabled::from_static("Suspended")), rule: None };
    let (request, meta) = asked("PutObjectLockConfiguration", http::Method::PUT, "/bucket?object-lock", put(Some(document)), ScriptMetadata::default());
    let error = s3lite_rt::block_on(put_object_lock_configuration(request)).expect_err("the only value of ObjectLockEnabled is Enabled");
    assert_eq!(error.code(), from_code(ERR_INVALID_ARGUMENT).code());
    assert!(meta.calls.lock().is_empty(), "the document is parsed before the bucket is asked about");
}

#[test]
fn a_bucket_that_was_not_created_with_object_lock_accepts_no_configuration() {
    let meta = ScriptMetadata { no_object_lock: true, ..Default::default() };
    let (request, meta) = asked("PutObjectLockConfiguration", http::Method::PUT, "/bucket?object-lock", put(Some(enabled())), meta);
    let error = s3lite_rt::block_on(put_object_lock_configuration(request)).expect_err("object lock is chosen when the bucket is created");
    assert_eq!(error.code(), from_code(ERR_OBJECT_LOCK_CONFIGURATION_NOT_ALLOWED).code());
    assert_eq!(*meta.calls.lock(), vec!["get_object_lock_config".to_string()], "the bucket is asked whether it has object lock at all");
    assert!(meta.written.lock().is_empty());
}

#[test]
fn a_refusal_of_the_metadata_system_is_an_internal_error() {
    let meta = ScriptMetadata { fail: Some("the metadata volume is gone".to_string()), ..Default::default() };
    let (request, _meta) = asked("PutObjectLockConfiguration", http::Method::PUT, "/bucket?object-lock", put(Some(enabled())), meta);
    let error = s3lite_rt::block_on(put_object_lock_configuration(request)).expect_err("the bucket cannot be asked about object lock without the metadata system");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[test]
fn a_configuration_of_a_bucket_that_has_object_lock_is_stored() {
    let meta = ScriptMetadata { object_lock: Some(Config::default()), ..Default::default() };
    let (request, meta) = asked("PutObjectLockConfiguration", http::Method::PUT, "/bucket?object-lock", put(Some(enabled())), meta);
    s3lite_rt::block_on(put_object_lock_configuration(request)).expect("a bucket created with object lock takes a configuration");
    assert_eq!(*meta.calls.lock(), vec!["get_object_lock_config".to_string(), "update bucket object-lock.xml".to_string()]);
    let written = meta.written.lock();
    assert_eq!((written[0].0.as_str(), written[0].1.as_str()), ("bucket", OBJECT_LOCK_CONFIG));
    let document = String::from_utf8(written[0].2.clone()).expect("the stored configuration is text");
    assert!(document.contains("Enabled"), "the stored configuration says that object lock is enabled: {document}");
}

#[test]
fn a_refusal_of_the_store_is_an_internal_error() {
    let meta = ScriptMetadata {
        object_lock: Some(Config::default()),
        write_fail: Some("the metadata volume is gone".to_string()),
        ..Default::default()
    };
    let (request, meta) = asked("PutObjectLockConfiguration", http::Method::PUT, "/bucket?object-lock", put(Some(enabled())), meta);
    let error = s3lite_rt::block_on(put_object_lock_configuration(request)).expect_err("the configuration cannot be written without the store");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert!(meta.written.lock().is_empty());
}

#[test]
fn the_stored_configuration_is_answered() {
    let meta = ScriptMetadata { object_lock: Some(Config { xmlns: String::new(), object_lock_enabled: "Enabled".to_string(), rule: None }), ..Default::default() };
    let (request, meta) = asked("GetObjectLockConfiguration", http::Method::GET, "/bucket?object-lock", GetObjectLockConfigurationInput { bucket: "bucket".to_string(), expected_bucket_owner: None }, meta);
    let answer = s3lite_rt::block_on(Adapter.get_object_lock_configuration(request)).expect("a stored configuration is answered");
    let document = answer.output.object_lock_configuration.expect("the answer carries the configuration");
    assert_eq!(document.object_lock_enabled.as_ref().map(ObjectLockEnabled::as_str), Some("Enabled"));
    assert!(document.rule.is_none(), "a configuration without a rule answers without one");
    assert_eq!(*meta.calls.lock(), vec!["get_object_lock_config".to_string()]);
}

#[test]
fn a_bucket_without_a_stored_configuration_is_an_internal_error() {
    let (request, meta) = asked("GetObjectLockConfiguration", http::Method::GET, "/bucket?object-lock", GetObjectLockConfigurationInput { bucket: "bucket".to_string(), expected_bucket_owner: None }, ScriptMetadata::default());
    let error = s3lite_rt::block_on(get_object_lock_configuration(request)).expect_err("the metadata system has no configuration to answer");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(*meta.calls.lock(), vec!["get_object_lock_config".to_string()]);
}
