use super::*;
use crate::iam_sys::test_support::app_with_memory_iam;
use crate::internal::logger::{ReqInfo, request_info, set_req_info};
use crate::pkg::policy;
use crate::{AuthCtx, AuthPorts, IAMSys, ObjRef, ReqHead};
use crate::iam_sys::NewServiceAccountOpts;
use crate::auth_handler_unread_tags::bucket_policy_tests::UnreachableAuthorizationEndpoint;
use crate::internal::auth;
use crate::{PARENT_CLAIM, SESSION_POLICY_NAME_EXTRACTED};
use crate::internal::config::policy::plugin;
use crate::pkg::net::parse_httpurl;
use http::{HeaderMap, Method};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::ERR_ACCESS_DENIED;
use serde_json::{Map, json};
use std::sync::Arc;

fn report_request() -> (Ctx, ReqHead) {
    let request = ReqHead::new(
        &Method::GET, &"/reports/daily.csv".parse().unwrap(), &HeaderMap::new(), "192.0.2.10:41000", true,
    );
    let ctx = set_req_info(&Ctx::background(), ReqInfo::default());
    let info = request_info(&ctx);
    info.set_bucket_name("reports".to_owned());
    info.set_object_name("daily.csv".to_owned());
    (ctx, request)
}

async fn reader_of_nothing(iam: &IAMSys, access_key: &str, secret: &str) {
    let request = crate::admin_types::AddOrUpdateUserReq {
        secret_key: secret.to_owned(),
        status: crate::admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    };
    iam.create_user(&Ctx::background(), access_key, request).await.unwrap();
}

#[tokio::test]
async fn the_root_account_itself_is_never_asked_for_a_grant_it_does_not_carry() {
    let (app, _iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let (ctx, request) = report_request();
    request_info(&ctx).set_cred((*auth.active_cred().read()).clone());

    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, policy::GET_OBJECT_ACTION, target).await,
        "the root account is not denied for want of a policy it never had");
}

#[tokio::test]
async fn a_service_account_born_of_the_root_account_keeps_its_potential_grant() {
    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let setup = Ctx::background();
    let options = NewServiceAccountOpts {
        access_key: "reports-replicator".to_owned(),
        secret_key: "unit-root-child-key".to_owned(),
        ..Default::default()
    };
    iam.new_service_account(&setup, "unit-root", Vec::new(), options).await.unwrap();
    let (identity, valid) = iam.check_key(&setup, "reports-replicator").await.unwrap();
    assert!(valid);

    let (ctx, request) = report_request();
    request_info(&ctx).set_cred(identity.credentials);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, policy::GET_OBJECT_ACTION, target).await,
        "a child of the root account is treated as the root account for this");
}

#[tokio::test]
async fn an_unassigned_caller_that_owns_the_object_is_never_told_that_nothing_could_allow() {
    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    reader_of_nothing(&iam, "report-reader", "unit-unowned-reader-key").await;
    let (identity, valid) = iam.check_key(&Ctx::background(), "report-reader").await.unwrap();
    assert!(valid);

    let (ctx, request) = report_request();
    request_info(&ctx).set_cred(identity.credentials);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    assert!(!can_potentially_allow_action_with(&auth, &ctx, &request, policy::GET_OBJECT_ACTION, target).await,
        "without a grant and without ownership the action cannot be allowed");

    request_info(&ctx).set_owner(true);
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, policy::GET_OBJECT_ACTION, target).await,
        "the owner of the object is never told that no policy could allow the action");
}

// A session policy that grants the read only for an object carrying one tag.
const TAGGED_DAILY_JSON: &str = r#"{"Version":"2012-10-17","Statement":[{
    "Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/daily.csv",
    "Condition":{"StringEquals":{"s3:ExistingObjectTag/team":"audit"}}
}]}"#;

// A temporary session as the request layer holds it: the claims of its session token, with the
// session policy decoded once by the request authentication.
fn session_of_the_root_account(access_key: &str, session_policy: &str) -> auth::Credentials {
    let mut claims = Map::from_iter([
        (SESSION_POLICY_NAME_EXTRACTED.to_string(), json!(session_policy)),
        (PARENT_CLAIM.to_owned(), json!("unit-root")),
        ("exp".to_owned(), json!(Timestamp::now().unix() + 900)),
    ]);
    let mut credential = auth::create_new_credentials_with_metadata(
        access_key, "unit-root-session-key", &mut claims, "unit-iam-signing-key",
    ).unwrap();
    credential.parent_user = "unit-root".to_owned();
    credential.claims = claims.into_iter().collect();
    credential
}

#[tokio::test]
async fn a_session_of_the_root_account_keeps_the_grant_its_parent_never_stored() {
    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    let setup = Ctx::background();
    let session = session_of_the_root_account("reports-session", TAGGED_DAILY_JSON);
    iam.set_temp_user(&setup, &session.access_key, session.clone(), "").await.unwrap();

    let (ctx, request) = report_request();
    request_info(&ctx).set_cred(session);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    let action = policy::GET_OBJECT_ACTION;
    assert_eq!(authorize_versioned_request_with_existing_tags(&auth, &ctx, &request, (action, ""), "").await,
        ERR_ACCESS_DENIED, "the session policy grants the read only for an object tagged for audit");

    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await,
        "the tag is still to be read, and the empty policy set of the root account is no denial for a session born of it");
}

#[tokio::test]
async fn the_owner_of_an_object_is_never_told_that_nothing_could_allow_even_when_a_plugin_decides() {
    let (app, iam) = app_with_memory_iam().await;
    let auth = AuthCtx::of(app);
    reader_of_nothing(&iam, "report-reader", "unit-plugin-reader-key").await;
    let (identity, valid) = iam.check_key(&Ctx::background(), "report-reader").await.unwrap();
    assert!(valid);

    let transport = reqwest::Client::builder().no_proxy()
        .dns_resolver(Arc::new(UnreachableAuthorizationEndpoint)).build().unwrap();
    let endpoint = plugin::new(plugin::Args {
        url: Some(parse_httpurl("http://authorization.invalid/decide").unwrap()),
        transport: Some(transport),
        ..Default::default()
    }).unwrap();
    auth.iam.set_authz_plugin(Some(Arc::new(endpoint)));

    let (ctx, request) = report_request();
    request_info(&ctx).set_cred(identity.credentials);
    let target = ObjRef { bucket: "reports", object: "daily.csv" };
    let action = policy::GET_OBJECT_ACTION;
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await,
        "the grants live in the plugin, so the local store cannot claim there is none");

    request_info(&ctx).set_owner(true);
    assert!(can_potentially_allow_action_with(&auth, &ctx, &request, action, target).await,
        "the owner of the object is never told that nothing could allow, whatever the plugin answers");
}
