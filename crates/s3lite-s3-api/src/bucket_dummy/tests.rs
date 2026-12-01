//! The bucket sub-resources this server answers with fixed content: the ACL of the owner, the verdicts of a bucket ACL
//! write, website, transfer acceleration, request payment and logging. Every one of them first checks that the bucket
//! exists, and none of them writes anything.

use super::*;
use crate::s3::Adapter;
use s3s::S3 as _;
use crate::doubles_tests::{ScriptedObjects, headers, request};
use s3lite_types::cmd::BucketInfo;
use s3lite_types::reloc::api_errors::{ERR_MALFORMED_XML, ERR_NO_SUCH_WEBSITE_CONFIGURATION, ERR_NOT_IMPLEMENTED};
use s3s::dto::BucketCannedACL;
use s3s::S3ErrorCode;
use std::sync::Arc;

/// The request of a fixed bucket sub-resource over a process state where the bucket exists.
fn asked<T>(api: &str, uri: &str, input: T) -> (S3Request<T>, Arc<ScriptedObjects>) {
    let script = ScriptedObjects { bucket: Some(BucketInfo::default()), ..Default::default() };
    request(api, ("bucket", ""), http::Method::GET, uri, headers(&[]), input, script)
}

/// The same request for a bucket the object layer does not know.
fn missing<T>(api: &str, uri: &str, input: T) -> (S3Request<T>, Arc<ScriptedObjects>) {
    request(api, ("bucket", ""), http::Method::GET, uri, headers(&[]), input, ScriptedObjects::default())
}

#[test]
fn the_acl_of_a_bucket_is_its_owner_with_full_control() {
    let (request, layer) = asked("GetBucketAcl", "/bucket?acl", GetBucketAclInput { bucket: "bucket".to_string(), ..Default::default() });
    let out = s3lite_rt::block_on(Adapter.get_bucket_acl(request)).expect("an existing bucket has an ACL").output;
    let grants = out.grants.expect("the ACL always answers its one grant");
    assert_eq!(grants.len(), 1, "this server knows exactly one grant");
    assert_eq!(grants[0].permission.as_ref().map(|permission| permission.as_str()), Some(Permission::FULL_CONTROL));
    let grantee = grants[0].grantee.as_ref().expect("the grant names its grantee");
    let who = out.owner.expect("the ACL names its owner");
    assert_eq!(grantee.id, who.id, "the single grant goes to the owner the answer names");
    assert_eq!(grantee.display_name, who.display_name);
    assert_eq!(who.display_name.as_deref(), Some("s3lite"), "the owner every bucket has is this server");
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket"], "the bucket has to exist before its ACL is shown");
}

#[test]
fn a_bucket_that_is_not_there_is_answered_before_its_acl() {
    let (request, layer) = missing("GetBucketAcl", "/bucket?acl", GetBucketAclInput { bucket: "bucket".to_string(), ..Default::default() });
    let error = s3lite_rt::block_on(get_bucket_acl(request)).expect_err("there is no ACL for a bucket that does not exist");
    assert_eq!(error.code(), &S3ErrorCode::InternalError, "the layer says the bucket is gone in its own words");
    assert_eq!(error.request_id().as_deref(), Some("req-9"), "the failure of a bucket check still names the request");
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket"]);
}

/// An ACL document as a client sends it: one grant with the given permission.
fn document(permission: &str) -> AccessControlPolicy {
    AccessControlPolicy {
        grants: Some(vec![Grant { grantee: None, permission: Some(Permission::from(permission.to_string())) }]),
        ..Default::default()
    }
}

#[test]
fn the_private_canned_acl_is_accepted_and_writes_nothing() {
    let input = PutBucketAclInput { bucket: "bucket".to_string(), acl: Some(BucketCannedACL::from_static(BucketCannedACL::PRIVATE)), ..Default::default() };
    let (request, layer) = asked("PutBucketAcl", "/bucket?acl", input);
    s3lite_rt::block_on(Adapter.put_bucket_acl(request)).expect("the private ACL is the one this server serves anyway");
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket"], "a canned ACL writes no metadata");
}

#[test]
fn any_other_canned_acl_is_not_implemented() {
    let input = PutBucketAclInput { bucket: "bucket".to_string(), acl: Some(BucketCannedACL::from_static(BucketCannedACL::PUBLIC_READ)), ..Default::default() };
    let (request, layer) = asked("PutBucketAcl", "/bucket?acl", input);
    let error = s3lite_rt::block_on(put_bucket_acl(request)).expect_err("a public ACL cannot be served by this server");
    assert_eq!(error.code(), from_code(ERR_NOT_IMPLEMENTED).code());
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket"], "the bucket is checked before its ACL is refused");
}

#[test]
fn an_acl_document_is_accepted_only_when_it_grants_full_control() {
    let accepted = PutBucketAclInput { bucket: "bucket".to_string(), access_control_policy: Some(document(Permission::FULL_CONTROL)), ..Default::default() };
    let (request, _) = asked("PutBucketAcl", "/bucket?acl", accepted);
    s3lite_rt::block_on(put_bucket_acl(request)).expect("a document granting only full control asks for the ACL this server has");

    let refused = PutBucketAclInput { bucket: "bucket".to_string(), access_control_policy: Some(document("READ")), ..Default::default() };
    let (request, _) = asked("PutBucketAcl", "/bucket?acl", refused);
    let error = s3lite_rt::block_on(put_bucket_acl(request)).expect_err("a grant of anything but full control cannot be served");
    assert_eq!(error.code(), from_code(ERR_NOT_IMPLEMENTED).code());
}

#[test]
fn an_acl_document_without_a_grant_is_refused_as_not_implemented() {
    let empty = PutBucketAclInput { bucket: "bucket".to_string(), access_control_policy: Some(AccessControlPolicy { grants: None, ..Default::default() }), ..Default::default() };
    let (request, _) = asked("PutBucketAcl", "/bucket?acl", empty);
    let error = s3lite_rt::block_on(put_bucket_acl(request)).expect_err("a document without a grant grants nothing");
    assert_eq!(error.code(), from_code(ERR_NOT_IMPLEMENTED).code());

    let no_permission = PutBucketAclInput { bucket: "bucket".to_string(), access_control_policy: Some(AccessControlPolicy { grants: Some(vec![Grant { grantee: None, permission: None }]), ..Default::default() }), ..Default::default() };
    let (request, _) = asked("PutBucketAcl", "/bucket?acl", no_permission);
    let error = s3lite_rt::block_on(put_bucket_acl(request)).expect_err("a grant that does not say what it grants is no grant");
    assert_eq!(error.code(), from_code(ERR_NOT_IMPLEMENTED).code());
}

#[test]
fn an_acl_request_with_neither_a_canned_acl_nor_a_document_is_malformed() {
    let (request, layer) = asked("PutBucketAcl", "/bucket?acl", PutBucketAclInput { bucket: "bucket".to_string(), ..Default::default() });
    let error = s3lite_rt::block_on(put_bucket_acl(request)).expect_err("the request of PutBucketAcl has to say something");
    assert_eq!(error.code(), from_code(ERR_MALFORMED_XML).code());
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket"], "the bucket is checked before the body is read");
}

#[test]
fn a_bucket_never_has_a_website_configuration() {
    let (request, layer) = asked("GetBucketWebsite", "/bucket?website", GetBucketWebsiteInput { bucket: "bucket".to_string(), ..Default::default() });
    let error = s3lite_rt::block_on(Adapter.get_bucket_website(request)).expect_err("this server serves no static website hosting");
    assert_eq!(error.code(), from_code(ERR_NO_SUCH_WEBSITE_CONFIGURATION).code());
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket"], "the bucket still has to exist to be told so");

    let (request, _) = missing("GetBucketWebsite", "/bucket?website", GetBucketWebsiteInput { bucket: "bucket".to_string(), ..Default::default() });
    let error = s3lite_rt::block_on(get_bucket_website(request)).expect_err("a bucket that is not there has no website to miss");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[test]
fn deleting_a_website_configuration_answers_without_asking_the_layer() {
    let (request, layer) = asked("DeleteBucketWebsite", "/bucket?website", DeleteBucketWebsiteInput { bucket: "bucket".to_string(), ..Default::default() });
    s3lite_rt::block_on(Adapter.delete_bucket_website(request)).expect("deleting what was never there is not an error");
    assert!(layer.asked().is_empty(), "this handler never looks at the bucket");
}

#[test]
fn acceleration_and_logging_answer_their_fixed_content() {
    let (request, _) = asked("GetBucketAccelerateConfiguration", "/bucket?accelerate", GetBucketAccelerateConfigurationInput { bucket: "bucket".to_string(), ..Default::default() });
    let out = s3lite_rt::block_on(Adapter.get_bucket_accelerate_configuration(request)).expect("an unconfigured bucket answers its acceleration").output;
    assert_eq!(out.status, None, "transfer acceleration is never configured");

    let (request, layer) = missing("GetBucketAccelerateConfiguration", "/bucket?accelerate", GetBucketAccelerateConfigurationInput { bucket: "bucket".to_string(), ..Default::default() });
    let error = s3lite_rt::block_on(get_bucket_accelerate_configuration(request)).expect_err("an unknown bucket has no acceleration to answer");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
    assert_eq!(layer.asked(), vec!["get_bucket_info bucket"]);

    let (request, _) = asked("GetBucketLogging", "/bucket?logging", GetBucketLoggingInput { bucket: "bucket".to_string(), ..Default::default() });
    let out = s3lite_rt::block_on(Adapter.get_bucket_logging(request)).expect("an unconfigured bucket answers its logging").output;
    assert_eq!(out.logging_enabled, None, "server access logging is never configured");
}

#[test]
fn the_request_payment_is_always_the_bucket_owner() {
    let (request, _) = asked("GetBucketRequestPayment", "/bucket?payment", GetBucketRequestPaymentInput { bucket: "bucket".to_string(), ..Default::default() });
    let out = s3lite_rt::block_on(Adapter.get_bucket_request_payment(request)).expect("the payer is always the bucket owner").output;
    assert_eq!(out.payer.as_ref().map(|payer| payer.as_str()), Some(Payer::BUCKET_OWNER));

    let (request, _) = missing("GetBucketRequestPayment", "/bucket?payment", GetBucketRequestPaymentInput { bucket: "bucket".to_string(), ..Default::default() });
    let error = s3lite_rt::block_on(get_bucket_request_payment(request)).expect_err("an unknown bucket has no payer");
    assert_eq!(error.code(), &S3ErrorCode::InternalError);
}

#[tokio::test]
async fn writing_an_acl_or_reading_logging_reports_a_missing_bucket() {
    use s3lite_types::cmd::BucketNotFound;

    let unavailable = || ScriptedObjects {
        bucket_info_error: parking_lot::Mutex::new(Some(BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into())),
        ..Default::default()
    };
    let (put, put_layer) = request(
        "PutBucketAcl", ("bucket", ""), http::Method::PUT, "/bucket?acl", headers(&[]),
        PutBucketAclInput { bucket: "bucket".into(), ..Default::default() }, unavailable(),
    );
    let (get, get_layer) = request(
        "GetBucketLogging", ("bucket", ""), http::Method::GET, "/bucket?logging", headers(&[]),
        GetBucketLoggingInput { bucket: "bucket".into(), ..Default::default() }, unavailable(),
    );

    let acl_error = Adapter.put_bucket_acl(put).await.unwrap_err();
    let logging_error = Adapter.get_bucket_logging(get).await.unwrap_err();

    assert_eq!(acl_error.code(), &S3ErrorCode::NoSuchBucket);
    assert_eq!(logging_error.code(), &S3ErrorCode::NoSuchBucket);
    assert_eq!(put_layer.asked(), ["get_bucket_info bucket"]);
    assert_eq!(get_layer.asked(), ["get_bucket_info bucket"]);
}
