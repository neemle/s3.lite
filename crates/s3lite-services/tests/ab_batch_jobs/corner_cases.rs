//! Corners of the batch job authorization, retry and expire code that the other files of this binary do not reach: tampered
//! submitters and principals, session policies that lose statements, a notification that never answers.
use anyhow::Result;
use async_trait::async_trait;
use crate::common::{
    auth_of, bare_state, job_user, request, root_credentials, service_account, signed_head,
    submitter_of, temporary_credentials,
};
use s3lite_batch::batch_authz::{
    BATCH_AUTHZ_MARKER, BatchAuthzRequest, BatchJobSubmitter, BatchJobSubmitterPtr,
    is_batch_job_authz_error,
};
use s3lite_batch::batch_expire::{BatchJobExpire, BatchJobExpireFilter, BatchJobExpirePurge};
use s3lite_batch::batch_handlers::BatchJobRequest;
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_principal::BatchJobPrincipal;
use s3lite_batch::batch_retry::{batch_iam_ready, is_batch_job_unavailable, validate_batch_job_admin_req};
use s3lite_config::internal::config::api;
use s3lite_iam::{AuthPorts, new_iam_handle};
use s3lite_pools::HealingTrackerPersist;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_replication::ActiveWorkerStatUpdate;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{
    AuthCtx, BUCKET_VERSIONING_CONFIG, BucketConfigUpdates, ENABLED_BUCKET_VERSIONING_CONFIG,
    ObjectDeleter, condition, iam_policy_claim_name_sa, service,
};
use s3lite_service_core::cmd::hub_ports::ReplicationStatsUpdates;
use s3lite_service_core::cmd::iam_support::SESSION_POLICY_NAME_EXTRACTED;
use s3lite_site_repl::sr_deps_ports::SrDepsPorts;
use s3lite_types::domain::types::batch_job_common_types::{BatchJobNotification, BatchJobRetry};
use s3lite_types::reloc::api_errors::{ERROR_CODES, ERR_SERVER_NOT_INITIALIZED};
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
use s3lite_ctx::Ctx;
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use std::sync::Arc;
use std::time::Duration;

fn document(statements: Vec<serde_json::Value>) -> String {
    serde_json::json!({"Version": "2012-10-17", "Statement": statements}).to_string()
}

fn allow_get(condition: Option<serde_json::Value>) -> serde_json::Value {
    let mut statement = serde_json::json!({"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::*"]});
    if let Some(condition) = condition {
        statement["Condition"] = condition;
    }
    statement
}

fn from_network() -> serde_json::Value {
    serde_json::json!({"IpAddress": {"aws:SourceIp": "10.0.0.0/8"}})
}

fn get(object: &str) -> BatchAuthzRequest {
    request(policy::GET_OBJECT_ACTION, "bucket", object)
}

async fn principal_of(server: &TestServer, credentials: &s3lite_services::internal::auth::Credentials) -> BatchJobPrincipal {
    Some(submitter_of(server, credentials)).principal(auth_of(server), &Ctx::background()).await.expect("principal")
}

#[test]
fn the_status_of_a_job_names_the_refused_keys_only_when_there_are_some() {
    let quiet = serde_json::to_value(BatchJobInfo::default().status_metric()).unwrap();
    assert!(quiet.get("keysRefused").is_none());
    let refusing = serde_json::to_value(BatchJobInfo { keys_refused: 2, ..Default::default() }.status_metric()).unwrap();
    assert_eq!(refusing["keysRefused"], 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_submitter_that_does_not_match_the_stored_identity_in_any_part_is_refused() {
    let server = TestServer::start("corner-binding").await;
    let user = job_user(&server, "erin").await;
    let bound = submitter_of(&server, &user);
    let tweaks: Vec<(&str, Box<dyn Fn(&mut BatchJobSubmitter)>)> = vec![
        ("type", Box::new(|submitter| submitter.type_ = "temporary".into())),
        ("parent", Box::new(|submitter| submitter.parent_user = "someone".into())),
        ("binding", Box::new(|submitter| submitter.binding = vec![0, 1, 2])),
        ("revocation", Box::new(|submitter| submitter.revoked_before = s3lite_time::Timestamp::from_unix(1_700_000_000, 0).unwrap())),
    ];
    for (what, tweak) in tweaks {
        let mut submitter = bound.clone();
        tweak(&mut submitter);
        let error = Some(submitter).principal(auth_of(&server), &Ctx::background()).await.err().expect("refused");
        assert!(is_batch_job_authz_error(&error), "{what}: {error}");
        assert!(error.to_string().contains("has changed"), "{what}: {error}");
    }

    let root = submitter_of(&server, &root_credentials());
    let other_root = BatchJobSubmitter { access_key: "another-root".into(), ..root.clone() };
    assert!(Some(other_root).principal(auth_of(&server), &Ctx::background()).await.err().expect("refused").to_string().contains("has changed"));
    let wrong_binding = BatchJobSubmitter { binding: vec![9, 9], ..root };
    assert!(Some(wrong_binding).principal(auth_of(&server), &Ctx::background()).await.err().expect("refused").to_string().contains("has changed"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_account_without_its_parent_and_policy_claims_may_do_nothing() {
    let server = TestServer::start("corner-service-claims").await;
    job_user(&server, "alice").await;
    let service = service_account(&server, "alice", None).await;
    let principal = principal_of(&server, &service).await;
    principal.authorize(get("key")).await.unwrap();

    let mut other_parent = principal.clone();
    other_parent.claims.insert("parent".into(), serde_json::json!("somebody-else"));
    assert!(is_batch_job_authz_error(&other_parent.authorize(get("key")).await.unwrap_err()));
    let mut no_policy_claim = principal.clone();
    no_policy_claim.claims.remove(&iam_policy_claim_name_sa());
    assert!(is_batch_job_authz_error(&no_policy_claim.authorize(get("key")).await.unwrap_err()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_policy_that_loses_a_statement_decides_with_what_is_left() {
    let server = TestServer::start("corner-narrowed").await;
    server.add_user("alice", "alice-secret-key", Some(&document(vec![allow_get(None)]))).await;
    let kept = document(vec![allow_get(None), allow_get(Some(from_network()))]);
    let temporary = temporary_credentials(&server, "alice", "policy-of-alice", Some(&kept)).await;
    let principal = principal_of(&server, &temporary).await;
    principal.authorize(get("key")).await.unwrap();

    // only the statement that needs the request is left: it grants nothing
    let guarded_only = document(vec![allow_get(Some(from_network()))]);
    let temporary = temporary_credentials(&server, "alice", "policy-of-alice", Some(&guarded_only)).await;
    let principal = principal_of(&server, &temporary).await;
    assert!(is_batch_job_authz_error(&principal.authorize(get("key")).await.unwrap_err()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_deny_of_the_session_policy_that_needs_the_request_refuses_the_action() {
    let server = TestServer::start("corner-session-deny").await;
    server.add_user("alice", "alice-secret-key", Some(&document(vec![allow_get(None)]))).await;
    let deny = serde_json::json!({"Effect": "Deny", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::*"], "Condition": from_network()});
    let session = document(vec![allow_get(None), deny]);
    let temporary = temporary_credentials(&server, "alice", "policy-of-alice", Some(&session)).await;
    let principal = principal_of(&server, &temporary).await;
    let error = principal.authorize(get("key")).await.unwrap_err();
    assert!(error.to_string().contains("depends on request context"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn several_statements_that_need_the_request_are_all_dropped() {
    let server = TestServer::start("corner-dropped") .await;
    let user = server.add_user("alice", "alice-secret-key", Some(&document(vec![allow_get(Some(from_network())), allow_get(Some(from_network())), allow_get(None)]))).await;
    let principal = principal_of(&server, &user).await;
    principal.authorize(get("key")).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn claims_never_stand_for_the_values_the_job_or_the_object_supplies() {
    let server = TestServer::start("corner-claim-values").await;
    let user = job_user(&server, "alice").await;
    let mut principal = principal_of(&server, &user).await;
    for name in ["ExistingObjectTag/team", "RequestObjectTag/team", "x-amz-server-side-encryption", "object-lock-mode", "prefix", "authType", "versionid", "plain-claim"] {
        principal.claims.insert(name.into(), serde_json::json!("claimed"));
    }
    let values = principal.condition_values(&get("key"));
    for dropped in ["existingobjecttag/team", "requestobjecttag/team", "x-amz-server-side-encryption", "object-lock-mode", "prefix", "versionid"] {
        assert!(!values.contains_key(dropped), "{dropped}");
    }
    assert_eq!(values["authType"], vec![BATCH_AUTHZ_MARKER.to_string()]);
    assert_eq!(values["plain-claim"], vec!["claimed".to_string()]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_policy_claim_that_is_not_text_or_not_a_policy_stops_the_authorization() {
    let server = TestServer::start("corner-session-claim").await;
    server.add_user("alice", "alice-secret-key", Some(&document(vec![allow_get(None)]))).await;
    let temporary = temporary_credentials(&server, "alice", "policy-of-alice", None).await;
    let principal = principal_of(&server, &temporary).await;

    let mut not_text = principal.clone();
    not_text.claims.insert(SESSION_POLICY_NAME_EXTRACTED.clone(), serde_json::json!(5));
    assert!(is_batch_job_authz_error(&not_text.authorize(get("key")).await.unwrap_err()));

    let mut not_a_policy = principal.clone();
    not_a_policy.claims.insert(SESSION_POLICY_NAME_EXTRACTED.clone(), serde_json::json!("this is not a policy"));
    let error = not_a_policy.authorize(get("key")).await.unwrap_err();
    assert!(is_batch_job_unavailable(&error), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_derived_credential_without_a_mapped_policy_uses_the_policies_of_its_claims() {
    let server = TestServer::start("corner-claim-policies").await;
    server.add_user("alice", "alice-secret-key", Some(&document(vec![allow_get(None)]))).await;
    server.add_user("carol", "carol-secret-key", None).await;
    let temporary = temporary_credentials(&server, "carol", "policy-of-alice", None).await;
    let principal = principal_of(&server, &temporary).await;

    let mut claimed = principal.clone();
    claimed.claims.insert("policy".into(), serde_json::json!("policy-of-alice"));
    claimed.authorize(get("key")).await.unwrap();
}

struct Hanging;

#[async_trait::async_trait]
impl s3lite_services::internal::http::RoundTripper for Hanging {
    async fn round_trip_streaming(&self, _request: ::http::Request<s3lite_services::internal::http::ReqBody>) -> Result<::http::Response<s3lite_services::internal::http::ReqBody>> {
        std::future::pending().await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_notification_that_is_never_answered_ends_when_its_context_does() {
    let server = TestServer::start("corner-notify-hang").await;
    *server.app.repl.remote_instance_transport.write().unwrap() = Some(Arc::new(Hanging));
    let expire = BatchJobExpire { notification_cfg: BatchJobNotification { endpoint: "http://notify.example/hook".into(), ..Default::default() }, ..Default::default() };
    let ctx = Ctx::background().child();
    let stopper = ctx.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(100)).await;
        stopper.cancel();
    });
    let error = expire.notify(&server.app.repl, &ctx, Vec::new()).await.unwrap_err();
    assert!(error.to_string().contains("context canceled"), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_iam_of_a_state_that_has_no_store_is_not_ready_and_a_server_without_notification_does_not_take_the_request() {
    let bare = bare_state();
    *bare.iam.iam_sys.write() = Some(new_iam_handle(AuthCtx::of(bare)));
    assert!(!batch_iam_ready(&bare.iam));

    let server = TestServer::start("corner-no-notification").await;
    let saved = server.app.notify.notification_sys.read().clone();
    server.app.notify.notification_sys.svc_set(None);
    let head = signed_head("POST", "/admin/v3/start-job", b"x", ("rootaccesskey", "rootsecretkey1234", ""), "s3");
    let error = validate_batch_job_admin_req(server.app, &Ctx::background(), &head).await.err().expect("refused");
    server.app.notify.notification_sys.svc_set(saved);
    assert_eq!(error.code, ERROR_CODES[&ERR_SERVER_NOT_INITIALIZED].code);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_versions_a_rule_retains_may_be_delete_markers_that_are_removed_too() {
    let server = TestServer::start("corner-expire-markers").await;
    server.make_bucket("bucket").await;
    let sys = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&Ctx::background(), "bucket", BUCKET_VERSIONING_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG.clone()).await.unwrap();
    let versioned = ObjectOptions { versioned: true, ..Default::default() };
    let oldest = server.put_object_with("bucket", "k", b"one", versioned.clone()).await.version_id;
    ObjectLayer::delete_object(&server.objects(), &Ctx::background(), "bucket", "k", versioned.clone()).await.unwrap();
    let newest = server.put_object_with("bucket", "k", b"two", versioned).await.version_id;

    let expire = BatchJobExpire {
        api_version: "v1".into(),
        bucket: "bucket".into(),
        retry: BatchJobRetry { attempts: 2, delay: 1_000_000, ..Default::default() },
        rules: vec![BatchJobExpireFilter { type_: "object".into(), purge: BatchJobExpirePurge { retain_versions: 1, ..Default::default() }, ..Default::default() }],
        ..Default::default()
    };
    let job = BatchJobRequest { id: "gaps-markers".into(), expire: Some(expire.clone()), submitter: Some(Arc::new(submitter_of(&server, &root_credentials()))), ..Default::default() };
    expire.start(&Ctx::background(), server.objects(), &job, server.app).await.unwrap();
    let still = |version: String| {
        let api = server.objects();
        async move { api.get_object_info(&Ctx::background(), "bucket", "k", ObjectOptions { version_id: version, ..Default::default() }).await.is_ok() }
    };
    assert!(still(newest).await);
    assert!(!still(oldest).await);
}

