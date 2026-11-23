//! Authorization of a request: who may do what to which bucket and object, for the owner, for IAM users, for anonymous
//! callers under a bucket policy, per version, and the checks that look for an explicit deny or for a possible grant.
use anyhow::{Error, anyhow};
use s3lite_iam::AuthPorts;
use s3lite_iam::auth_handler_unread_tags::{
    authorize_versioned_request_with_existing_tags,
    authorize_versioned_request_with_potential_tags,
    authorize_versioned_request_with_tag_candidates, authorize_versioned_request_with_tags_with,
    authorize_versioned_request_with_unread_tags, can_potentially_allow_action_with,
    is_action_explicitly_denied_with, object_version_action, with_scoped_req_object,
};
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_request_auth::{
    action_uses_object_version, authorize_request_with, authorize_request_with_existing_tags_with,
    authorize_request_with_tags_with,
};
use s3lite_request_auth::auth_handler::{
    PutCaller, authorize_bucket_request_with, authorize_head_with,
    authorize_replication_delete_with, delete_object_action, is_put_action_allowed_caller_with,
};
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AuthCtx, BUCKET_POLICY_CONFIG, BucketConfigUpdates, ObjRef, TagCtx, document};
use s3lite_service_core::cmd::auth_types::ReqHead;
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NONE};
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
use crate::support::{request_ctx, request_head, ObjectScope};
use s3lite_ctx::Ctx;
use s3lite_services::internal::auth;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::{TestServer, ROOT_ACCESS_KEY, ROOT_SECRET_KEY};

fn allow_policy(actions: &[&str], resources: &[&str]) -> String {
    serde_json::json!({
        "Version": "2012-10-17",
        "Statement": [{"Effect": "Allow", "Action": actions, "Resource": resources}],
    })
    .to_string()
}

fn root(server: &TestServer) -> auth::Credentials {
    auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() }
        .tap(|credentials| assert_eq!(credentials.access_key, server.app.iam.active_cred.read().access_key))
}

trait Tap: Sized {
    fn tap(self, check: impl FnOnce(&Self)) -> Self {
        check(&self);
        self
    }
}
impl Tap for auth::Credentials {}

async fn set_bucket_policy(server: &TestServer, bucket: &str, document: &str) {
    let sys = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&Ctx::background(), bucket, BUCKET_POLICY_CONFIG, document.as_bytes().to_vec()).await.expect("bucket policy");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_without_a_caller_is_judged_as_anonymous() {
    let server = TestServer::start("authz-noinfo").await;
    let auth = AuthCtx::of(server.app);
    let head = request_head("GET", "/bucket/key");
    let ctx = Ctx::background();
    assert_eq!(authorize_head_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_bucket_request_with(&auth, &ctx, &head, policy::LIST_BUCKET_ACTION).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_replication_delete_with(&auth, &ctx, &head).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_existing_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, "v1"), "").await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_tag_candidates(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, "v1"), ERR_ACCESS_DENIED).await, ERR_ACCESS_DENIED);
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, TagCtx::default()).await, "no bucket policy denies it");
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, ObjRef { bucket: "bucket", object: "key" }).await);
    let scoped = with_scoped_req_object(&ctx, "bucket", "key", "", || async { ERR_NONE }).await;
    assert_eq!(scoped, ERR_NONE, "the closure runs with the names scoped");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_owner_may_do_everything() {
    let server = TestServer::start("authz-owner").await;
    let auth = AuthCtx::of(server.app);
    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&root(&server), true, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_head_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_NONE);
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::DELETE_BUCKET_ACTION).await, ERR_NONE);
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, TagCtx::default()).await);
    assert!(can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, ObjRef { bucket: "bucket", object: "key" }).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_may_do_what_its_policy_allows_and_nothing_else() {
    let server = TestServer::start("authz-user").await;
    let auth = AuthCtx::of(server.app);
    let cred = server.add_user("reader", "readersecret12345", Some(&allow_policy(&["s3:GetObject", "s3:ListBucket"], &["arn:aws:s3:::bucket", "arn:aws:s3:::bucket/*"]))).await;
    let head = request_head("GET", "/bucket/key");

    let ctx = request_ctx(&cred, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_NONE);
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::PUT_OBJECT_ACTION).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_request_with_existing_tags_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, "a=b").await, ERR_NONE);
    assert_eq!(authorize_request_with_tags_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, TagCtx { existing: "", request: Some("a=b") }).await, ERR_NONE);
    // s3:ListBucket also lets the user list the versions of the bucket
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::LIST_BUCKET_VERSIONS_ACTION).await, ERR_NONE);
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::LIST_BUCKET_MULTIPART_UPLOADS_ACTION).await, ERR_ACCESS_DENIED);

    let elsewhere = request_ctx(&cred, false, ObjectScope::new("other", "key"));
    assert_eq!(authorize_request_with(&auth, &elsewhere, &head, policy::GET_OBJECT_ACTION).await, ERR_ACCESS_DENIED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_request_is_judged_without_the_object_and_the_object_comes_back() {
    let server = TestServer::start("authz-bucket").await;
    let auth = AuthCtx::of(server.app);
    let cred = server.add_user("lister", "listersecret12345", Some(&allow_policy(&["s3:ListBucket"], &["arn:aws:s3:::bucket"]))).await;
    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&cred, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_bucket_request_with(&auth, &ctx, &head, policy::LIST_BUCKET_ACTION).await, ERR_NONE, "the policy names the bucket and not its objects");
    assert_eq!(s3lite_services::internal::logger::get_req_info(&ctx).unwrap().object_name.get(), "key");
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::LIST_BUCKET_ACTION).await, ERR_ACCESS_DENIED, "with the object name the resource is another one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn anonymous_callers_are_judged_by_the_bucket_policy_alone() {
    let server = TestServer::start("authz-anonymous").await;
    server.make_bucket("public").await;
    let auth = AuthCtx::of(server.app);
    let head = request_head("GET", "/public/key");
    let anonymous = auth::Credentials::default();
    let ctx = request_ctx(&anonymous, false, ObjectScope::new("public", "key"));
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_ACCESS_DENIED);
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, ObjRef { bucket: "public", object: "key" }).await);

    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Principal": "*", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::public/*"]},
        {"Effect": "Deny", "Principal": "*", "Action": ["s3:DeleteObject"], "Resource": ["arn:aws:s3:::public/*"]},
    ]})
    .to_string();
    set_bucket_policy(&server, "public", &document).await;
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION).await, ERR_NONE);
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::PUT_OBJECT_ACTION).await, ERR_ACCESS_DENIED);
    assert!(can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, ObjRef { bucket: "public", object: "key" }).await);
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &head, policy::PUT_OBJECT_ACTION, ObjRef { bucket: "public", object: "key" }).await);
    assert!(is_action_explicitly_denied_with(&auth, &ctx, &head, policy::DELETE_OBJECT_ACTION, TagCtx::default()).await);
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, TagCtx::default()).await);

    // listing all buckets is never granted by a bucket policy: it goes through IAM, where nothing is allowed
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::LIST_ALL_MY_BUCKETS_ACTION).await, ERR_ACCESS_DENIED);

    // a bucket without a policy has no deny either
    let other = request_ctx(&anonymous, false, ObjectScope::new("nopolicy", "key"));
    assert!(!is_action_explicitly_denied_with(&auth, &other, &head, policy::GET_OBJECT_ACTION, TagCtx::default()).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_explicit_deny_of_an_iam_policy_is_found_and_a_missing_grant_is_not_a_deny() {
    let server = TestServer::start("authz-deny").await;
    let auth = AuthCtx::of(server.app);
    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:*"], "Resource": ["arn:aws:s3:::*"]},
        {"Effect": "Deny", "Action": ["s3:DeleteObject"], "Resource": ["arn:aws:s3:::bucket/*"]},
    ]})
    .to_string();
    let cred = server.add_user("mixed", "mixedsecret123456", Some(&document)).await;
    let nothing = server.add_user("nothing", "nothingsecret1234", None).await;
    let head = request_head("DELETE", "/bucket/key");

    let ctx = request_ctx(&cred, false, ObjectScope::new("bucket", "key"));
    assert!(is_action_explicitly_denied_with(&auth, &ctx, &head, policy::DELETE_OBJECT_ACTION, TagCtx::default()).await);
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, TagCtx::default()).await);
    assert_eq!(authorize_request_with(&auth, &ctx, &head, policy::DELETE_OBJECT_ACTION).await, ERR_ACCESS_DENIED);

    let ctx = request_ctx(&nothing, false, ObjectScope::new("bucket", "key"));
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &head, policy::DELETE_OBJECT_ACTION, TagCtx::default()).await);
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, ObjRef { bucket: "bucket", object: "key" }).await, "no policy, no grant");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_action_is_judged_per_version() {
    let server = TestServer::start("authz-version").await;
    let auth = AuthCtx::of(server.app);
    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:GetObjectVersion", "s3:DeleteObjectVersion"], "Resource": ["arn:aws:s3:::bucket/*"],
         "Condition": {"StringEquals": {"s3:versionid": "v1"}}},
        {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::bucket/plain"]},
    ]})
    .to_string();
    let cred = server.add_user("versioned", "versionedsecret123", Some(&document)).await;
    let head = request_head("GET", "/bucket/key");

    let ctx = request_ctx(&cred, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_versioned_request_with_tags_with(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, "v1"), TagCtx::default()).await, ERR_NONE);
    assert_eq!(authorize_versioned_request_with_tags_with(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, "v2"), TagCtx::default()).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_tags_with(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, ""), TagCtx::default()).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_existing_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, "v1"), "a=b").await, ERR_NONE);
    // the version of the request is restored after the check
    assert_eq!(s3lite_services::internal::logger::get_req_info(&ctx).unwrap().version_id.get(), "");

    let plain = request_ctx(&cred, false, ObjectScope::new("bucket", "plain"));
    assert_eq!(authorize_versioned_request_with_tags_with(&auth, &plain, &head, (policy::GET_OBJECT_ACTION, "v9"), TagCtx::default()).await, ERR_NONE, "the unversioned grant covers the object whatever the version");

    // the action of a delete names the version only when there is one
    assert_eq!(delete_object_action(""), policy::DELETE_OBJECT_ACTION);
    assert_eq!(delete_object_action("v1"), policy::DELETE_OBJECT_VERSION_ACTION);
    for versioned in [policy::DELETE_OBJECT_ACTION, policy::GET_OBJECT_TAGGING_ACTION, policy::BYPASS_GOVERNANCE_RETENTION_ACTION] {
        assert!(action_uses_object_version(versioned));
    }
    assert!(!action_uses_object_version(policy::PUT_OBJECT_ACTION));
    assert_eq!(object_version_action(policy::GET_OBJECT_ACTION, ""), (policy::GET_OBJECT_ACTION, false));
    for (base, versioned) in [
        (policy::GET_OBJECT_ACTION, policy::GET_OBJECT_VERSION_ACTION),
        (policy::GET_OBJECT_TAGGING_ACTION, policy::GET_OBJECT_VERSION_TAGGING_ACTION),
        (policy::PUT_OBJECT_TAGGING_ACTION, policy::PUT_OBJECT_VERSION_TAGGING_ACTION),
        (policy::DELETE_OBJECT_TAGGING_ACTION, policy::DELETE_OBJECT_VERSION_TAGGING_ACTION),
    ] {
        assert_eq!(object_version_action(base, "v1"), (versioned, true));
    }
    assert_eq!(object_version_action(policy::PUT_OBJECT_ACTION, "v1"), (policy::PUT_OBJECT_ACTION, false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_explicit_deny_of_a_version_action_is_not_overridden_by_the_unversioned_grant() {
    let server = TestServer::start("authz-version-deny").await;
    let auth = AuthCtx::of(server.app);
    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::bucket/*"]},
        {"Effect": "Deny", "Action": ["s3:GetObjectVersion"], "Resource": ["arn:aws:s3:::bucket/*"]},
    ]})
    .to_string();
    let cred = server.add_user("denied", "deniedsecret1234567", Some(&document)).await;
    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&cred, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_versioned_request_with_tags_with(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, "v1"), TagCtx::default()).await, ERR_ACCESS_DENIED);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tags_that_could_not_be_read_decide_between_candidate_tag_sets() {
    let server = TestServer::start("authz-tags").await;
    let auth = AuthCtx::of(server.app);
    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::bucket/*"],
         "Condition": {"StringEquals": {"s3:ExistingObjectTag/team": "blue"}}},
    ]})
    .to_string();
    let cred = server.add_user("tagged", "taggedsecret1234567", Some(&document)).await;
    let head = request_head("GET", "/bucket/key");
    let ctx = request_ctx(&cred, false, ObjectScope::new("bucket", "key"));

    // without the tags of the object the grant does not apply
    assert_eq!(authorize_versioned_request_with_existing_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, ""), "").await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_existing_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, ""), "team=blue").await, ERR_NONE);

    // a failed read of the tags of the object: a server error lets the candidates of the policy decide, a client error does not
    let server_failure = anyhow!("disk gone");
    let client_failure = Error::new(ObjectNotFound::default());
    assert_eq!(authorize_versioned_request_with_unread_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, ""), &server_failure).await, ERR_NONE);
    assert_eq!(authorize_versioned_request_with_unread_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, ""), &client_failure).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, "v1")).await, ERR_NONE);
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, (policy::PUT_OBJECT_ACTION, "")).await, ERR_ACCESS_DENIED);

    let unconditional = server.add_user("allowed", "allowedsecret1234567", Some(&allow_policy(&["s3:GetObject"], &["arn:aws:s3:::bucket/*"]))).await;
    let ctx = request_ctx(&unconditional, false, ObjectScope::new("bucket", "key"));
    assert_eq!(authorize_versioned_request_with_unread_tags(&auth, &ctx, &head, (policy::GET_OBJECT_ACTION, ""), &server_failure).await, ERR_NONE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_request_names_are_scoped_to_a_target_and_restored() {
    let server = TestServer::start("authz-scope").await;
    let ctx = request_ctx(&root(&server), true, ObjectScope::new("bucket", "key"));
    let info = s3lite_services::internal::logger::get_req_info(&ctx).unwrap();
    let seen = with_scoped_req_object(&ctx, "other", "target", "v7", || {
        let info = info.clone();
        async move {
            assert_eq!((info.bucket_name.get().as_str(), info.object_name.get().as_str(), info.version_id.get().as_str()), ("other", "target", "v7"));
            ERR_NONE
        }
    })
    .await;
    assert_eq!(seen, ERR_NONE);
    assert_eq!((info.bucket_name.get().as_str(), info.object_name.get().as_str(), info.version_id.get().as_str()), ("bucket", "key", ""));
}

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
