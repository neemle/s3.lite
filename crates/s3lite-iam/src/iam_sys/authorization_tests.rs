use super::administration_tests::{add_reader, get_report, report_policy};
use super::test_support::{stored_iam_for, stored_client};
use crate::internal::config::identity::openid;
use crate::internal::{arn, auth};
use crate::pkg::policy;
use crate::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use serde_json::{Map, Value, json};
use std::sync::Arc;

fn daily_only() -> policy::Policy {
    policy::Policy::unmarshal_json(br#"{"Version":"2012-10-17","Statement":[{
        "Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/daily.csv"
    }]}"#).unwrap()
}

pub(super) async fn reader_with_reports_policy() -> IAMSys {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    let key = MappedPolicyKey { name: "report-reader", user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, key, "read-reports").await.unwrap();
    iam
}

pub(super) fn signed_temporary_key(parent: &str, extra_claims: Map<String, Value>) -> auth::Credentials {
    let expires_at = Timestamp::now().unix() + 900;
    let mut claims = extra_claims;
    claims.insert(PARENT_CLAIM.to_owned(), json!(parent));
    claims.insert("exp".to_owned(), json!(expires_at));
    let mut credentials = auth::create_new_credentials_with_metadata(
        "daemon-session", "unit-daemon-session-key", &mut claims, "unit-iam-signing-key",
    ).unwrap();
    credentials.parent_user = parent.to_owned();
    credentials
}

pub(super) async fn authorized_args(iam: &IAMSys, ctx: &Ctx, access_key: &str) -> policy::Args {
    let (_, claims) = iam.get_account_with_claims(ctx, access_key).await.unwrap();
    let mut args = get_report(access_key, "reports");
    args.claims = claims.map().into_iter().collect();
    args
}

#[tokio::test]
async fn the_sts_session_policy_limits_the_requests_allowed_by_its_parent() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let encoded = STANDARD.encode(serde_json::to_vec(&daily_only()).unwrap());
    let claims = Map::from_iter([(policy::SESSION_POLICY_NAME.to_owned(), json!(encoded))]);
    let credential = signed_temporary_key("report-reader", claims);
    iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "").await.unwrap();
    let args = authorized_args(&iam, &ctx, &credential.access_key).await;
    assert!(iam.is_allowed(args.clone()).await);

    let mut other_report = args.clone();
    other_report.object_name = "monthly.csv".into();
    assert!(!iam.is_allowed(other_report).await);
    let (_, session) = iam.get_temporary_account(&ctx, &credential.access_key).await.unwrap();
    assert_eq!(session, Some(daily_only()));
}

#[tokio::test]
async fn a_directory_sts_role_uses_its_configured_policies_and_denies_an_unmapped_role() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let role = arn::new_iam_role_arn("report-reader", "us-east-1").unwrap();
    iam.roles_map.write().insert(role.clone(), "read-reports".into());
    let claims = Map::from_iter([(ROLE_ARN_CLAIM.to_owned(), json!(role.string()))]);
    let credential = signed_temporary_key("directory-subject", claims);
    iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "").await.unwrap();
    let args = authorized_args(&iam, &ctx, &credential.access_key).await;
    assert!(iam.is_allowed(args.clone()).await);
    let batch: &dyn IamBatchPolicies = &iam;
    let principal = BatchJobPrincipal {
        access_key: credential.access_key,
        parent_user: credential.parent_user,
        claims: args.claims.clone(),
        temp: true,
        ..Default::default()
    };
    let snapshot = batch.batch_snapshot(&ctx).await;
    let (mapped, session) = batch.batch_local_policies(&principal, &args, true, Some(&*snapshot)).await.unwrap();
    assert_eq!(mapped, Some(report_policy()));
    assert!(session.is_none());
    iam.roles_map.write().remove(&role);
    let (mapped, _) = batch.batch_local_policies(&principal, &args, true, Some(&*snapshot)).await.unwrap();
    assert!(mapped.unwrap().statements.is_empty());
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn service_account_checks_compose_the_embedded_and_parent_policies() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let options = NewServiceAccountOpts {
        access_key: "audit-service".to_owned(),
        secret_key: "unit-audit-service-key".to_owned(),
        session_policy: Some(daily_only()),
        ..Default::default()
    };
    iam.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();
    let args = authorized_args(&iam, &ctx, "audit-service").await;
    assert!(iam.is_allowed(args.clone()).await);
    let mut other_report = args.clone();
    other_report.object_name = "monthly.csv".into();
    assert!(!iam.is_allowed(other_report).await);
    let key = MappedPolicyKey { name: "report-reader", user_type: REG_USER, is_group: false };
    iam.policy_db_set(&ctx, key, "").await.unwrap();
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn batch_snapshots_apply_persisted_parent_policies_and_the_verified_session_policy() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let encoded = STANDARD.encode(serde_json::to_vec(&daily_only()).unwrap());
    let claims = Map::from_iter([(policy::SESSION_POLICY_NAME.to_owned(), json!(encoded))]);
    let credential = signed_temporary_key("report-reader", claims);
    iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "").await.unwrap();
    let args = authorized_args(&iam, &ctx, &credential.access_key).await;
    let principal = BatchJobPrincipal {
        access_key: credential.access_key,
        parent_user: credential.parent_user,
        claims: args.claims.clone(),
        temp: true,
        ..Default::default()
    };
    let batch: &dyn IamBatchPolicies = &iam;
    let snapshot = batch.batch_snapshot(&ctx).await;
    let (mapped, session) = batch.batch_local_policies(&principal, &args, true, Some(&*snapshot)).await.unwrap();
    assert_eq!(mapped, Some(report_policy()));
    assert_eq!(session, Some(daily_only()));
    let (mapped, session) = batch.batch_local_policies(&principal, &args, false, None).await.unwrap();
    assert!(mapped.is_none());
    assert_eq!(session, Some(daily_only()));
}

#[tokio::test]
async fn batch_policies_for_a_regular_user_read_their_own_policy_assignments() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let principal = BatchJobPrincipal { access_key: "report-reader".into(), ..Default::default() };
    let args = get_report(&principal.access_key, "reports");
    let batch: &dyn IamBatchPolicies = &iam;
    let snapshot = batch.batch_snapshot(&ctx).await;
    let (mapped, session) = batch.batch_local_policies(&principal, &args, true, Some(&*snapshot)).await.unwrap();
    assert_eq!(mapped, Some(report_policy()));
    assert!(session.is_none());
}

#[tokio::test]
async fn authorization_refuses_to_combine_an_unreadable_named_policy() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let path = get_policy_doc_path("corrupt");
    stored_client(&iam).put(&path, b"{", None).await.unwrap();
    let args = get_report("report-reader", "reports");
    assert!(!iam.does_policy_allow("read-reports,corrupt", args).await);
    assert!(iam.get_combined_policy(&["read-reports".into(), "corrupt".into()]).await.is_err());
    assert!(iam.info_policy("read-reports").is_ok());
}

#[tokio::test]
async fn a_web_identity_session_uses_its_policy_claim_when_its_mapping_is_removed() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE).await;
    let ctx = Ctx::background();
    iam.set_policy(&ctx, "read-reports", report_policy()).await.unwrap();
    iam.open_id_config.write().arn_provider_cfgs_map.insert(
        openid::DUMMY_ROLE_ARN.clone(),
        Arc::new(openid::ProviderCfg { claim_name: "policy".into(), ..Default::default() }),
    );
    let claims = Map::from_iter([("policy".to_owned(), json!("read-reports"))]);
    let credential = signed_temporary_key("web-identity-subject", claims);
    iam.set_temp_user(&ctx, &credential.access_key, credential.clone(), "read-reports").await.unwrap();
    let args = authorized_args(&iam, &ctx, &credential.access_key).await;
    let mapping = MappedPolicyKey { name: &credential.parent_user, user_type: STS_USER, is_group: false };
    iam.policy_db_set(&ctx, mapping, "").await.unwrap();
    assert!(iam.policy_db_get(&credential.parent_user, &[]).await.unwrap().is_empty());
    assert!(iam.is_allowed(args.clone()).await);
    let (stored, found) = iam.identity_record(&credential.access_key).unwrap();
    assert!(found);
    assert_eq!(iam.policy_sets_for_explicit_deny(&stored.credentials).await, [vec![report_policy()]]);
    iam.purge_expired_credentials_for_external_sso(&ctx).await;
    assert!(iam.identity_record(&credential.access_key).unwrap().1);

    let batch: &dyn IamBatchPolicies = &iam;
    let principal = BatchJobPrincipal {
        access_key: credential.access_key,
        parent_user: credential.parent_user,
        claims: args.claims.clone(),
        temp: true,
        ..Default::default()
    };
    {
        let snapshot = batch.batch_snapshot(&ctx).await;
        let (mapped, session) = batch.batch_local_policies(&principal, &args, true, Some(&*snapshot)).await.unwrap();
        assert_eq!(mapped, Some(report_policy()));
        assert!(session.is_none());
    }

    iam.delete_policy(&ctx, "read-reports", true).await.unwrap();
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn owner_service_accounts_inherit_owner_access_or_use_their_session_policy() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE).await;
    let ctx = Ctx::background();
    let inherited = NewServiceAccountOpts {
        access_key: "owner-reporting".into(),
        secret_key: "unit-owner-reporting-key".into(),
        ..Default::default()
    };
    iam.new_service_account(&ctx, "unit-root", Vec::new(), inherited).await.unwrap();
    let unrestricted = authorized_args(&iam, &ctx, "owner-reporting").await;
    assert!(iam.is_allowed(unrestricted).await);

    let limited = NewServiceAccountOpts {
        access_key: "owner-daily".into(),
        secret_key: "unit-owner-daily-key".into(),
        session_policy: Some(daily_only()),
        ..Default::default()
    };
    iam.new_service_account(&ctx, "unit-root", Vec::new(), limited).await.unwrap();
    let mut restricted = authorized_args(&iam, &ctx, "owner-daily").await;
    assert!(iam.is_allowed(restricted.clone()).await);
    restricted.object_name = "monthly.csv".into();
    assert!(!iam.is_allowed(restricted).await);
}

#[tokio::test]
async fn owner_and_inherited_service_accounts_do_not_load_batch_session_policies() {
    let iam = reader_with_reports_policy().await;
    let ctx = Ctx::background();
    let batch: &dyn IamBatchPolicies = &iam;
    let mut owner = get_report("unit-root", "reports");
    owner.is_owner = true;
    let principal = BatchJobPrincipal { typ: BATCH_SUBMITTER_ROOT.to_owned(), ..Default::default() };
    assert_eq!(batch.batch_local_policies(&principal, &owner, true, None).await.unwrap(), (None, None));

    let options = NewServiceAccountOpts {
        access_key: "batch-reporting".into(),
        secret_key: "unit-batch-reporting-key".into(),
        ..Default::default()
    };
    let (credential, _) = iam.new_service_account(&ctx, "report-reader", Vec::new(), options).await.unwrap();
    let args = authorized_args(&iam, &ctx, &credential.access_key).await;
    let principal = BatchJobPrincipal {
        access_key: credential.access_key,
        parent_user: credential.parent_user,
        claims: args.claims.clone(),
        service: true,
        ..Default::default()
    };
    let snapshot = batch.batch_snapshot(&ctx).await;
    assert_eq!(batch.batch_local_policies(&principal, &args, true, Some(&*snapshot)).await.unwrap(), (Some(report_policy()), None));
}
