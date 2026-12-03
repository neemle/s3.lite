use super::*;
use crate::iam_sys::test_support::app_with_memory_iam;
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::pkg::policy;
use crate::{AppState, AuthCtx, BucketPolicyQueries, IAMSys, MappedPolicyKey, ObjRef, REG_USER, ReqHead, TagCtx};
use http::{HeaderMap, Method};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{InsufficientReadQuorum, ObjectNotFound, VersionNotFound};
use s3lite_types::reloc::api_errors::{ERR_ACCESS_DENIED, ERR_NONE};
use std::sync::Arc;
use reqwest::dns::{Name, Resolve, Resolving};
use std::future::ready;
use crate::iam_sys::new_iam_handle;
use crate::internal::auth;
use crate::internal::config::policy::plugin;
use crate::pkg::net::parse_httpurl;

struct ReportsPolicy(Arc<policy::BucketPolicy>);

s3lite_service_core::impl_hub_any!(ReportsPolicy);

#[async_trait::async_trait]
impl BucketPolicyQueries for ReportsPolicy {
    async fn get_value(&self, bucket: &str) -> anyhow::Result<Arc<policy::BucketPolicy>> {
        anyhow::ensure!(bucket == "reports", "no policy for {bucket}");
        Ok(self.0.clone())
    }

    async fn is_allowed(&self, args: policy::BucketPolicyArgs) -> bool {
        args.bucket_name == "reports" && self.0.is_allowed(&args)
    }
}

fn local_bucket_policy(document: &[u8]) -> AppState {
    let app = AppState::new();
    let policy = policy::parse_bucket_policy_config(document, "reports").unwrap();
    *app.buckets.policy_sys.write() = Some(Arc::new(ReportsPolicy(Arc::new(policy))));
    app
}

fn anonymous_report_request() -> (Ctx, ReqHead) {
    let request = ReqHead::new(
        &Method::GET, &"/reports/daily.csv".parse().unwrap(), &HeaderMap::new(), "192.0.2.10:41000", true,
    );
    let ctx = set_req_info(&Ctx::background(), ReqInfo::default());
    let info = request_info(&ctx);
    info.set_bucket_name("reports".to_owned());
    info.set_object_name("daily.csv".to_owned());
    (ctx, request)
}

#[tokio::test]
async fn unread_object_tags_can_expose_a_retryable_storage_error_without_exposing_a_missing_key() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let action = policy::GET_OBJECT_ACTION;
    let candidates = policy_existing_object_tags_with(&auth, &ctx, &request, action).await;
    assert_eq!(candidates, ["team=audit"]);
    let failure = anyhow::Error::new(InsufficientReadQuorum::default());
    let result = authorize_request_with_unread_tags(&auth, &ctx, &request, action, &failure).await;
    assert_eq!(result, ERR_NONE);
    let missing = ObjectNotFound { bucket: "reports".into(), object: "daily.csv".into(), ..Default::default() };
    let failure = anyhow::Error::new(missing);
    let result = authorize_request_with_unread_tags(&auth, &ctx, &request, action, &failure).await;
    assert_eq!(result, ERR_ACCESS_DENIED);
}

#[tokio::test]
async fn an_explicit_deny_on_version_tags_suppresses_the_object_tag_header() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObjectTagging","s3:GetObjectVersionTagging"],
         "Resource":"arn:aws:s3:::reports/*"},
        {"Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersionTagging",
         "Resource":"arn:aws:s3:::reports/*","Condition":{"StringEquals":{"s3:ExistingObjectTag/visibility":"private"}}}
    ]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    assert!(!can_return_object_tags_header(&auth, &ctx, &request, "archive-v1", "visibility=private").await);
    assert!(can_return_object_tags_header(&auth, &ctx, &request, "archive-v1", "visibility=public").await);
    assert!(can_return_object_tags_header(&auth, &ctx, &request, "", "visibility=private").await);
    assert!(request_info(&ctx).version_id.get().is_empty());
}

#[tokio::test]
async fn a_missing_bucket_policy_supplies_no_anonymous_tag_candidates_or_deny() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/visibility":"private"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    request_info(&ctx).set_bucket_name("other-reports".to_owned());
    let action = policy::GET_OBJECT_ACTION;
    let tags = TagCtx { existing: "visibility=private", request: None };
    assert!(policy_existing_object_tags_with(&auth, &ctx, &request, action).await.is_empty());
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &request, action, tags).await);
}

#[tokio::test]
async fn a_versioned_request_falls_back_to_the_base_grant_until_an_explicit_deny_applies() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"},
        {"Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersion","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:versionid":"550e8400-e29b-41d4-a716-446655440000"}}}
    ]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let retired = (policy::GET_OBJECT_ACTION, "550e8400-e29b-41d4-a716-446655440000");
    let active = (policy::GET_OBJECT_ACTION, "550e8400-e29b-41d4-a716-446655440001");
    let denied = authorize_versioned_request_with_existing_tags(&auth, &ctx, &request, retired, "").await;
    let allowed = authorize_versioned_request_with_existing_tags(&auth, &ctx, &request, active, "").await;
    assert_eq!(denied, ERR_ACCESS_DENIED);
    assert_eq!(allowed, ERR_NONE);
    assert!(request_info(&ctx).version_id.get().is_empty());
}

#[tokio::test]
async fn an_unread_tag_check_uses_the_version_grant_and_keeps_the_original_request_context() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersion","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let versioned = (policy::GET_OBJECT_ACTION, "550e8400-e29b-41d4-a716-446655440001");
    let failure = anyhow::Error::new(InsufficientReadQuorum::default());
    let potential = authorize_versioned_request_with_potential_tags(&auth, &ctx, &request, versioned).await;
    let unavailable = authorize_versioned_request_with_unread_tags(&auth, &ctx, &request, versioned, &failure).await;
    assert_eq!(potential, ERR_NONE);
    assert_eq!(unavailable, ERR_NONE);
    assert!(request_info(&ctx).version_id.get().is_empty());

    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    let action = policy::GET_OBJECT_VERSION_ACTION;
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await);
    let target = ObjRef { bucket: "other-reports", object: "unrelated.txt" };
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await);
    assert_eq!(request_info(&ctx).bucket_name.get(), "reports");
    assert_eq!(request_info(&ctx).object_name.get(), "daily.csv");
}

#[tokio::test]
async fn a_missing_version_keeps_a_tag_condition_unresolved() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersion","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit","s3:versionid":"550e8400-e29b-41d4-a716-446655440001"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, head) = anonymous_report_request();
    let action = (policy::GET_OBJECT_ACTION, "550e8400-e29b-41d4-a716-446655440001");
    let missing = anyhow::Error::new(VersionNotFound {
        bucket: "reports".into(), object: "daily.csv".into(), version_id: action.1.into(), ..Default::default()
    });
    assert_eq!(authorize_versioned_request_with_unread_tags(&auth, &ctx, &head, action, &missing).await, ERR_ACCESS_DENIED);
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, action).await, ERR_NONE);

    let no_version = (policy::GET_OBJECT_ACTION, "");
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, no_version).await, ERR_ACCESS_DENIED);
    assert!(request_info(&ctx).version_id.get().is_empty());
}

#[tokio::test]
async fn a_plain_public_read_can_be_authorized_before_the_object_tags_are_available() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/daily.csv"
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, head) = anonymous_report_request();
    let action = policy::GET_OBJECT_ACTION;
    let failure = anyhow::Error::new(InsufficientReadQuorum::default());
    assert_eq!(authorize_request_with_unread_tags(&auth, &ctx, &head, action, &failure).await, ERR_NONE);
    assert_eq!(authorize_versioned_request_with_unread_tags(&auth, &ctx, &head, (action, ""), &failure).await, ERR_NONE);
    assert_eq!(authorize_versioned_request_with_potential_tags(&auth, &ctx, &head, (action, "")).await, ERR_NONE);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(can_potentially_allow_action_with(&auth, &ctx, &head, action, target).await);
}

#[tokio::test]
async fn a_base_tag_deny_hides_the_header_even_when_the_version_allows_tagging() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObjectVersionTagging","Resource":"arn:aws:s3:::reports/*"},
        {"Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObjectTagging","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"private"}}}
    ]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, head) = anonymous_report_request();
    let version = "550e8400-e29b-41d4-a716-446655440001";
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, version, "classification=private").await);
    assert!(can_return_object_tags_header(&auth, &ctx, &head, version, "classification=public").await);
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "classification=public").await);
}

async fn named_reader_with_tag_policy() -> (&'static AppState, Arc<IAMSys>) {
    let (app, iam) = app_with_memory_iam().await;
    let ctx = Ctx::background();
    let request = crate::admin_types::AddOrUpdateUserReq {
        secret_key: "unit-iam-tag-reader-key".to_owned(),
        status: crate::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    iam.create_user(&ctx, "reports-auditor", request).await.unwrap();
    let definition = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[
        {"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}},
        {"Effect":"Deny","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
         "Condition":{"StringEquals":{"s3:ExistingObjectTag/classification":"private"}}}
    ]}"#).unwrap();
    iam.set_policy(&ctx, "auditor-tag-policy", definition).await.unwrap();
    let key = MappedPolicyKey { name: "reports-auditor", user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, key, "auditor-tag-policy").await.unwrap();
    (app, iam)
}

#[tokio::test]
async fn named_iam_users_get_tag_candidates_from_their_policy_and_explicit_denies_still_apply() {
    let (app, iam) = named_reader_with_tag_policy().await;
    let auth = AuthCtx::of(app);
    let (ctx, request) = anonymous_report_request();
    let (identity, valid) = iam.check_key(&ctx, "reports-auditor").await.unwrap();
    assert!(valid);
    request_info(&ctx).set_cred(identity.credentials);
    let action = policy::GET_OBJECT_ACTION;
    let candidates = policy_existing_object_tags_with(&auth, &ctx, &request, action).await;
    assert!(candidates.iter().any(|tags| tags.split('&').any(|tag| tag == "team=audit")));
    let private = TagCtx { existing: "team=audit&classification=private", request: None };
    assert!(is_action_explicitly_denied_with(&auth, &ctx, &request, action, private).await);
    let public = TagCtx { existing: "team=audit&classification=public", request: None };
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &request, action, public).await);
}

#[tokio::test]
async fn a_tag_condition_can_contribute_a_potential_grant_for_the_correct_iam_action() {
    let (app, iam) = named_reader_with_tag_policy().await;
    let auth = AuthCtx::of(app);
    let (ctx, request) = anonymous_report_request();
    let (identity, valid) = iam.check_key(&ctx, "reports-auditor").await.unwrap();
    assert!(valid);
    request_info(&ctx).set_cred(identity.credentials);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    let read = policy::GET_OBJECT_ACTION;
    let tag = policy::GET_OBJECT_TAGGING_ACTION;
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, read, target).await);
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &request, tag, target).await);
    assert_eq!(request_info(&ctx).bucket_name.get(), "reports");
}

#[tokio::test]
async fn a_user_without_policy_assignments_has_no_potential_grant_to_read_an_object() {
    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let (ctx, head) = anonymous_report_request();
    let reader = crate::admin_types::AddOrUpdateUserReq {
        secret_key: "unit-unassigned-reader-key".into(),
        status: crate::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    iam.create_user(&ctx, "report-reader", reader).await.unwrap();
    let (identity, valid) = iam.check_key(&ctx, "report-reader").await.unwrap();
    assert!(valid);
    request_info(&ctx).set_cred(identity.credentials);

    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &head, policy::GET_OBJECT_ACTION, target).await);
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "team=audit").await);
}

#[tokio::test]
async fn a_signed_replication_read_returns_tags_only_while_its_replication_policy_allows() {
    use s3lite_s3client::signer::{EMPTY_SHA256, SignParams, SignRequest, sign_v4};
    use s3lite_time::Timestamp;

    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let (ctx, _) = anonymous_report_request();
    let access_key = "reports-replicator";
    let request = crate::admin_types::AddOrUpdateUserReq {
        secret_key: "unit-report-replication-key".into(),
        status: crate::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    iam.create_user(&ctx, access_key, request).await.unwrap();
    let definition = policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ReplicateTags","Resource":"arn:aws:s3:::reports/*"
    }]}"#).unwrap();
    iam.set_policy(&ctx, "replicate-report-tags", definition).await.unwrap();
    let mapping = MappedPolicyKey { name: access_key, user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, mapping, "replicate-report-tags").await.unwrap();
    let (identity, valid) = iam.check_key(&ctx, access_key).await.unwrap();
    assert!(valid);
    let mut signed = SignRequest {
        method: "GET".into(), host: "reports.example".into(), path: "/reports/daily.csv".into(), ..Default::default()
    };
    let params = SignParams::new(access_key, &identity.credentials.secret_key, "", "us-east-1");
    sign_v4(&mut signed, &params, EMPTY_SHA256, Timestamp::now());
    let mut headers = HeaderMap::new();
    headers.insert(http::header::HOST, signed.host.parse().unwrap());
    for (name, value) in signed.headers {
        headers.insert(http::header::HeaderName::from_bytes(name.as_bytes()).unwrap(), value.parse().unwrap());
    }
    let head = ReqHead::new(&Method::GET, &signed.path.parse().unwrap(), &headers, "192.0.2.10:41000", true);
    request_info(&ctx).set_cred(identity.credentials);

    let tagging = (policy::GET_OBJECT_TAGGING_ACTION, "");
    assert_eq!(authorize_versioned_request_with_existing_tags(&auth, &ctx, &head, tagging, "team=audit").await, ERR_ACCESS_DENIED);
    assert!(can_return_object_tags_header(&auth, &ctx, &head, "", "team=audit").await);
    iam.policy_db_set(&ctx, mapping, "").await.unwrap();
    assert!(!can_return_object_tags_header(&auth, &ctx, &head, "", "team=audit").await);
}
const REPORTS_ALLOW_ON_TAG: &[u8] = br#"{"Version":"2012-10-17","Statement":[{
    "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
    "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
}]}"#;

fn identity_backed_bucket_policy(document: &[u8]) -> &'static AppState {
    let app = Box::leak(Box::new(local_bucket_policy(document)));
    let auth = AuthCtx::of(app);
    *app.iam.iam_sys.write() = Some(new_iam_handle(auth));
    app
}

#[tokio::test]
async fn an_unloaded_identity_store_and_an_authorization_plugin_guess_no_object_tags() {
    let app = identity_backed_bucket_policy(REPORTS_ALLOW_ON_TAG);
    let auth = AuthCtx::of(app);
    let (ctx, request) = anonymous_report_request();
    request_info(&ctx).cred.set(auth::create_credentials("report-reader", "unit-reader-key").unwrap());
    let action = policy::GET_OBJECT_ACTION;

    assert!(policy_existing_object_tags_with(&auth, &ctx, &request, action).await.is_empty(),
        "an identity store that never loaded has no policy to read tag demands from");

    let endpoint = plugin::new(plugin::Args {
        url: Some(parse_httpurl("http://authorization.invalid/decide").unwrap()),
        ..Default::default()
    }).unwrap();
    auth.iam.set_authz_plugin(Some(Arc::new(endpoint)));

    assert!(policy_existing_object_tags_with(&auth, &ctx, &request, action).await.is_empty(),
        "the authorization plugin decides the request, so local policies are never searched for tags");
}

pub(super) struct UnreachableAuthorizationEndpoint;

impl Resolve for UnreachableAuthorizationEndpoint {
    fn resolve(&self, name: Name) -> Resolving {
        assert_eq!(name.as_str(), "authorization.invalid");
        Box::pin(ready(Err(std::io::Error::other("authorization endpoint unavailable").into())))
    }
}

const REPORTS_DENY_READ: &[u8] = br#"{"Version":"2012-10-17","Statement":[{
    "Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*"
}]}"#;

#[tokio::test]
async fn the_owner_of_an_object_is_never_told_that_a_policy_denies_the_action() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Deny","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let action = policy::GET_OBJECT_ACTION;
    let tags = TagCtx { existing: "team=audit", request: None };
    assert!(is_action_explicitly_denied_with(&auth, &ctx, &request, action, tags).await,
        "a caller that does not own the object is told about the deny");

    request_info(&ctx).set_owner(true);
    assert!(!is_action_explicitly_denied_with(&auth, &ctx, &request, action, tags).await,
        "the owner of the object is never reported an explicit deny");
}

#[tokio::test]
async fn a_tag_candidate_that_leaves_the_rest_of_the_statement_unsatisfied_grants_nothing() {
    let app = local_bucket_policy(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Principal":{"AWS":["*"]},"Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/*",
        "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit","aws:username":"auditor"}}
    }]}"#);
    let auth = AuthCtx::of(&app);
    let (ctx, request) = anonymous_report_request();
    let action = policy::GET_OBJECT_ACTION;
    assert_eq!(policy_existing_object_tags_with(&auth, &ctx, &request, action).await, ["team=audit"],
        "the tag test of the statement still names a candidate");

    let failure = anyhow::Error::new(InsufficientReadQuorum::default());
    assert_eq!(authorize_request_with_unread_tags(&auth, &ctx, &request, action, &failure).await, ERR_ACCESS_DENIED,
        "a candidate that fails the other test of the same statement never turns a storage error into access");
}

#[tokio::test]
async fn a_grant_that_is_not_stored_locally_is_assumed_to_exist() {
    let app = identity_backed_bucket_policy(REPORTS_DENY_READ);
    let auth = AuthCtx::of(app);
    let (ctx, request) = anonymous_report_request();
    request_info(&ctx).cred.set(auth::create_credentials("report-reader", "unit-reader-key").unwrap());
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    let action = policy::GET_OBJECT_ACTION;

    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await,
        "an identity store that never loaded cannot claim the caller holds no grant");

    let transport = reqwest::Client::builder().no_proxy()
        .dns_resolver(Arc::new(UnreachableAuthorizationEndpoint)).build().unwrap();
    let endpoint = plugin::new(plugin::Args {
        url: Some(parse_httpurl("http://authorization.invalid/decide").unwrap()),
        transport: Some(transport),
        ..Default::default()
    }).unwrap();
    auth.iam.set_authz_plugin(Some(Arc::new(endpoint)));

    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await,
        "the authorization plugin holds the grants, so no local policy set is searched for them");
}
