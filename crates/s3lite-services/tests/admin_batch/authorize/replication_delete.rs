use crate::prelude::*;
use crate::support::{ObjectScope, request_ctx, request_head};
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use crate::authorize::policy_judged::{allow_policy, set_bucket_policy};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replication_delete_needs_the_delete_and_respects_a_deny_of_the_named_version() {
    let server = TestServer::start("authz-repl-delete").await;
    let auth = AuthCtx::of(server.app);
    let allowed = server.add_user("replicator", "replicatorsecret12", Some(&allow_policy(&["s3:DeleteObject", "s3:DeleteObjectVersion"], &["arn:aws:s3:::bucket/*"]))).await;
    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:DeleteObject"], "Resource": ["arn:aws:s3:::bucket/*"]},
        {"Effect": "Deny", "Action": ["s3:DeleteObjectVersion"], "Resource": ["arn:aws:s3:::bucket/*"]},
    ]})
    .to_string();
    let limited = server.add_user("limited", "limitedsecret123456", Some(&document)).await;
    let nothing = server.add_user("empty", "emptysecret12345678", None).await;
    let head = request_head("DELETE", "/bucket/key");

    let unversioned = request_ctx(&limited, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_replication_delete_with(&auth, &unversioned, &head).await, ERR_NONE);
    let versioned = request_ctx(&limited, false, ObjectScope::new("bucket", "key").version("v1"));
    assert_eq!(authorize_replication_delete_with(&auth, &versioned, &head).await, ERR_ACCESS_DENIED);
    let versioned = request_ctx(&allowed, false, ObjectScope::new("bucket", "key").version("v1"));
    assert_eq!(authorize_replication_delete_with(&auth, &versioned, &head).await, ERR_NONE);
    let refused = request_ctx(&nothing, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_replication_delete_with(&auth, &refused, &head).await, ERR_ACCESS_DENIED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_put_action_is_checked_for_anonymous_callers_and_for_credentials() {
    let server = TestServer::start("authz-put").await;
    server.make_bucket("public").await;
    let auth = AuthCtx::of(server.app);
    let user = server.add_user("writer", "writersecret1234567", Some(&allow_policy(&["s3:PutObject", "s3:PutObjectRetention"], &["arn:aws:s3:::bucket/*"]))).await;
    let head = request_head("PUT", "/bucket/key");

    let caller = PutCaller { bucket_name: "bucket", object_name: "key", request_tags: Some("a=b"), cred: &user, owner: false };
    assert_eq!(is_put_action_allowed_caller_with(&auth, &head, policy::PUT_OBJECT_ACTION, caller).await, ERR_NONE);
    let caller = PutCaller { bucket_name: "bucket", object_name: "key", request_tags: None, cred: &user, owner: false };
    assert_eq!(is_put_action_allowed_caller_with(&auth, &head, policy::PUT_OBJECT_TAGGING_ACTION, caller).await, ERR_ACCESS_DENIED);

    // a retention action of a request that sets no retention is not checked
    let caller = PutCaller { bucket_name: "other", object_name: "key", request_tags: None, cred: &user, owner: false };
    assert_eq!(is_put_action_allowed_caller_with(&auth, &head, policy::PUT_OBJECT_RETENTION_ACTION, caller).await, ERR_NONE);
    let with_retention = ReqHead::new(
        &::http::Method::PUT,
        &"/other/key".parse().unwrap(),
        &{
            let mut headers = ::http::HeaderMap::new();
            headers.insert("x-amz-object-lock-mode", "GOVERNANCE".parse().unwrap());
            headers
        },
        "10.0.0.1:1",
        false,
    );
    let caller = PutCaller { bucket_name: "other", object_name: "key", request_tags: None, cred: &user, owner: false };
    assert_eq!(is_put_action_allowed_caller_with(&auth, &with_retention, policy::PUT_OBJECT_RETENTION_ACTION, caller).await, ERR_ACCESS_DENIED);

    let anonymous = auth::Credentials::default();
    let caller = PutCaller { bucket_name: "public", object_name: "key", request_tags: None, cred: &anonymous, owner: false };
    assert_eq!(is_put_action_allowed_caller_with(&auth, &head, policy::PUT_OBJECT_ACTION, caller).await, ERR_ACCESS_DENIED);
    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Principal": "*", "Action": ["s3:PutObject"], "Resource": ["arn:aws:s3:::public/*"]},
    ]})
    .to_string();
    set_bucket_policy(&server, "public", &document).await;
    let caller = PutCaller { bucket_name: "public", object_name: "key", request_tags: None, cred: &anonymous, owner: false };
    assert_eq!(is_put_action_allowed_caller_with(&auth, &head, policy::PUT_OBJECT_ACTION, caller).await, ERR_NONE);
}
