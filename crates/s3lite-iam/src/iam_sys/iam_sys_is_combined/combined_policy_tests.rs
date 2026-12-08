use super::super::administration_tests::{add_reader, get_report};
use super::super::authorization_tests::{authorized_args, reader_with_reports_policy, signed_temporary_key};
use super::super::test_support::{stored_client, stored_iam_for};
use crate::internal::config::identity::openid;
use crate::internal::arn;
use crate::pkg::policy;
use crate::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use s3lite_ctx::Ctx;
use serde_json::{Map, json};
use std::sync::Arc;

fn daily_only() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/daily.csv"
    }]}"#).unwrap()
}

// A policy that never allows reading an object, so the inherited side of a
// session can deny while the session policy of the same request allows.
fn list_only() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:ListBucket","Resource":"arn:aws:s3:::reports"
    }]}"#).unwrap()
}

fn encoded(policy: &policy::Policy) -> String {
    STANDARD.encode(serde_json::to_vec(policy).unwrap())
}

async fn service_account(iam: &IAMSys, ctx: &Ctx, parent: &str, access_key: &str, options: NewServiceAccountOpts) {
    let options = NewServiceAccountOpts {
        access_key: access_key.to_owned(),
        secret_key: format!("unit-{access_key}-secret-key"),
        ..options
    };
    iam.new_service_account(ctx, parent, Vec::new(), options).await.unwrap();
}

async fn reader_limited_to_listing(iam: &IAMSys, ctx: &Ctx) {
    add_reader(iam, ctx).await;
    iam.set_policy(ctx, "list-reports", list_only()).await.unwrap();
    let key = MappedPolicyKey { name: "report-reader", user_type: REG_USER, is_group: false };
    iam.policy_db_set(ctx, key, "list-reports").await.unwrap();
}

// An external identity provider whose sessions name policies in a JWT claim.
fn web_identity_policies(iam: &IAMSys) {
    iam.open_id_config.write().arn_provider_cfgs_map.insert(
        openid::DUMMY_ROLE_ARN.clone(),
        Arc::new(openid::ProviderCfg { claim_name: "policy".into(), ..Default::default() }),
    );
}


// The session token of a service account is signed with its own secret key, so
// the account holder chooses the payload of every claim in it.
#[tokio::test]
async fn a_service_account_session_naming_its_policy_type_in_a_non_text_claim_is_denied() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    service_account(&iam, &ctx, "report-reader", "audit-service", NewServiceAccountOpts::default()).await;
    let mut args = get_report("audit-service", "reports");
    args.claims = Map::from_iter([
        (PARENT_CLAIM.to_owned(), json!("report-reader")),
        (iam_policy_claim_name_sa(), json!(true)),
    ]).into_iter().collect();
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn a_service_account_with_a_role_arn_claim_is_evaluated_with_the_policies_of_that_role() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let role = arn::new_iam_role_arn("auditors", "us-east-1").unwrap();
    iam.roles_map.write().insert(role.clone(), "read-reports".into());
    let claims = Map::from_iter([(ROLE_ARN_CLAIM.to_owned(), json!(role.string()))]);
    service_account(&iam, &ctx, "report-reader", "auditing-service", NewServiceAccountOpts { claims, ..Default::default() }).await;
    let args = authorized_args(&iam, &ctx, "auditing-service").await;
    assert!(iam.is_allowed(args.clone()).await);

    // A role that maps to nothing leaves no policy to evaluate, which refuses
    // the request instead of leaving it unrestricted.
    iam.roles_map.write().remove(&role);
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn a_service_account_with_an_unparsable_role_arn_claim_is_denied() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let claims = Map::from_iter([(ROLE_ARN_CLAIM.to_owned(), json!("not-an-arn"))]);
    service_account(&iam, &ctx, "report-reader", "broken-service", NewServiceAccountOpts { claims, ..Default::default() }).await;
    let args = authorized_args(&iam, &ctx, "broken-service").await;
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn a_service_account_is_denied_when_the_policy_mapping_of_its_parent_cannot_be_read() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    service_account(&iam, &ctx, "departed-reader", "audit-service", NewServiceAccountOpts::default()).await;
    stored_client(&iam).put(&get_mapped_policy_path("departed-reader", REG_USER, false), b"{", None).await.unwrap();
    let args = authorized_args(&iam, &ctx, "audit-service").await;
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn a_service_account_is_denied_when_a_policy_document_it_names_cannot_be_read() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    web_identity_policies(&iam);
    let claims = Map::from_iter([("policy".to_owned(), json!("damaged"))]);
    service_account(&iam, &ctx, "departed-reader", "audit-service", NewServiceAccountOpts { claims, ..Default::default() }).await;
    stored_client(&iam).put(&get_policy_doc_path("damaged"), b"{", None).await.unwrap();
    let args = authorized_args(&iam, &ctx, "audit-service").await;
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn a_service_account_whose_policy_claim_names_a_deleted_policy_is_denied() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    web_identity_policies(&iam);
    let claims = Map::from_iter([("policy".to_owned(), json!("retired-reports"))]);
    service_account(&iam, &ctx, "departed-reader", "audit-service", NewServiceAccountOpts { claims, ..Default::default() }).await;
    let args = authorized_args(&iam, &ctx, "audit-service").await;
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn an_embedded_service_account_policy_never_widens_what_the_parent_policies_allow() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    reader_limited_to_listing(&iam, &ctx).await;
    service_account(&iam, &ctx, "report-reader", "audit-service",
        NewServiceAccountOpts { session_policy: Some(daily_only()), ..Default::default() }).await;
    let args = authorized_args(&iam, &ctx, "audit-service").await;
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn an_sts_session_of_the_server_account_needs_no_policy_of_its_own() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let credential = signed_temporary_key("unit-root", Map::new());
    iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "").await.unwrap();
    let args = authorized_args(&iam, &ctx, &credential.access_key).await;
    assert!(iam.is_allowed(args).await);
}

#[tokio::test]
async fn an_sts_session_is_denied_when_the_policy_mapping_of_its_parent_cannot_be_read() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let credential = signed_temporary_key("departed-reader", Map::new());
    iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "").await.unwrap();
    stored_client(&iam).put(&get_mapped_policy_path("departed-reader", REG_USER, false), b"{", None).await.unwrap();
    let args = authorized_args(&iam, &ctx, &credential.access_key).await;
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn an_sts_session_policy_never_widens_what_the_parent_policies_allow() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    reader_limited_to_listing(&iam, &ctx).await;
    let claims = Map::from_iter([(policy::SESSION_POLICY_NAME.to_owned(), json!(encoded(&daily_only())))]);
    let credential = signed_temporary_key("report-reader", claims);
    iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "").await.unwrap();
    let args = authorized_args(&iam, &ctx, &credential.access_key).await;
    assert!(!iam.is_allowed(args).await);
}
// The policy type of a service account is a claim of a token the account holder
// signs: it may claim an embedded policy and send none. Then only the parent
// policies are evaluated, and the account can gain nothing from the claim.
#[tokio::test]
async fn a_service_account_claiming_an_embedded_policy_it_never_sent_is_evaluated_with_only_its_parent_policies() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    service_account(&iam, &ctx, "report-reader", "audit-service", NewServiceAccountOpts::default()).await;
    let mut args = authorized_args(&iam, &ctx, "audit-service").await;
    args.claims = Map::from_iter([
        (PARENT_CLAIM.to_owned(), json!("report-reader")),
        (iam_policy_claim_name_sa(), json!(EMBEDDED_POLICY_TYPE)),
    ]).into_iter().collect();
    assert!(iam.is_allowed(args.clone()).await, "with no session policy in the token the parent policies decide alone");

    iam.set_policy(&ctx, "list-reports", list_only()).await.unwrap();
    let key = MappedPolicyKey { name: "report-reader", user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, key, "list-reports").await.unwrap();
    assert!(!iam.is_allowed(args).await, "and the account loses exactly what its parent loses");
}
