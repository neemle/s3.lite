use super::super::administration_tests::{add_reader, get_report, report_policy};
use super::super::authorization_tests::reader_with_reports_policy;
use super::super::test_support::{stored_client, stored_iam_for};
use crate::internal::config::identity::openid;
use crate::internal::{arn, auth};
use crate::pkg::policy;
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use serde_json::{Map, Value, json};
use std::sync::Arc;

const DAILY_JSON: &str = r#"{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":"s3:GetObject","Resource":"arn:aws:s3:::reports/daily.csv"}]}"#;

fn daily_only() -> policy::Policy {
    policy::Policy::unmarshal_json(DAILY_JSON.as_bytes()).unwrap()
}

// A temporary session as the request layer holds it: the claims of its session
// token, decoded once (the request authentication puts the extracted session
// policy claim into the same map).
fn session_credential(parent: &str, mut claims: Map<String, Value>) -> auth::Credentials {
    claims.insert(PARENT_CLAIM.to_owned(), json!(parent));
    claims.insert("exp".to_owned(), json!(Timestamp::now().unix() + 900));
    let mut credential = auth::create_new_credentials_with_metadata(
        "daemon-session", "unit-daemon-session-key", &mut claims, "unit-iam-signing-key",
    ).unwrap();
    credential.parent_user = parent.to_owned();
    credential.claims = claims.into_iter().collect();
    credential
}

// An external identity provider whose sessions name policies in a JWT claim.
fn policy_claim_provider(iam: &IAMSys) {
    iam.open_id_config.write().arn_provider_cfgs_map.insert(
        openid::DUMMY_ROLE_ARN.clone(),
        Arc::new(openid::ProviderCfg { claim_name: "policy".into(), ..Default::default() }),
    );
}

// The stored credential of a regular account, as a peer or a batch worker reads it.
fn stored_credential(iam: &IAMSys, access_key: &str) -> auth::Credentials {
    iam.identity_record(access_key).unwrap().0.credentials
}

#[tokio::test]
async fn the_root_credential_carries_no_policy_names_of_its_own() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let root = auth::create_credentials("unit-root", "unit-iam-signing-key").unwrap();
    assert_eq!(iam.policy_sets_for_explicit_deny(&root).await, [Vec::new()]);
    assert_eq!(iam.unread_tag_policy_sets(&root).await, [Vec::new()]);
}

#[tokio::test]
async fn a_directory_role_session_uses_the_policies_mapped_to_its_role_arn() {
    let iam = reader_with_reports_policy().await;
    let role = arn::new_iam_role_arn("directory-subject", "us-east-1").unwrap();
    iam.roles_map.write().insert(role.clone(), "read-reports".into());
    let session = session_credential("directory-subject", Map::from_iter([(ROLE_ARN_CLAIM.to_owned(), json!(role.string()))]));
    assert_eq!(
        iam.policy_sets_for_explicit_deny(&session).await,
        [vec![report_policy()]]
    );
    assert_eq!(iam.unread_tag_policy_sets(&session).await, [vec![report_policy()]]);

    // A role in another account: this server only supports the empty account-id
    // field, so no policy can be determined for such a claim.
    let foreign = Map::from_iter([(ROLE_ARN_CLAIM.to_owned(), json!("arn:aws:iam::123456789012:role/reports"))]);
    let foreign = session_credential("directory-subject", foreign);
    assert!(iam.policy_sets_for_explicit_deny(&foreign).await.is_empty());
    assert!(iam.unread_tag_policy_sets(&foreign).await.is_empty());
}

#[tokio::test]
async fn the_session_policy_of_a_temporary_key_is_a_set_of_its_own() {
    let iam = reader_with_reports_policy().await;
    let claims = Map::from_iter([(SESSION_POLICY_NAME_EXTRACTED.to_string(), json!(DAILY_JSON))]);
    let session = session_credential("report-reader", claims);
    assert_eq!(
        iam.policy_sets_for_explicit_deny(&session).await,
        [vec![report_policy()], vec![daily_only()]]
    );
    assert_eq!(
        iam.unread_tag_policy_sets(&session).await,
        [vec![report_policy()], vec![daily_only()]]
    );
}

#[tokio::test]
async fn an_account_without_policy_mappings_contributes_no_policy_set() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let credential = stored_credential(&iam, "report-reader");
    assert_eq!(iam.policy_sets_for_explicit_deny(&credential).await, [Vec::new()]);
    assert_eq!(iam.unread_tag_policy_sets(&credential).await, [Vec::new()]);
}

#[tokio::test]
async fn a_policy_claim_naming_an_unreadable_document_leaves_no_policy_set() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    policy_claim_provider(&iam);
    stored_client(&iam).put(&get_policy_doc_path("damaged"), b"{", None).await.unwrap();
    let session = session_credential("web-identity-subject", Map::from_iter([("policy".to_owned(), json!("damaged"))]));
    assert_eq!(iam.policy_sets_for_explicit_deny(&session).await, [Vec::new()]);
    assert_eq!(iam.unread_tag_policy_sets(&session).await, [Vec::new()]);
}

#[tokio::test]
async fn a_policy_claim_naming_an_absent_policy_merges_nothing() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    policy_claim_provider(&iam);
    let session = session_credential("web-identity-subject", Map::from_iter([("policy".to_owned(), json!("retired-reports"))]));
    assert_eq!(iam.policy_sets_for_explicit_deny(&session).await, [Vec::new()]);
    assert_eq!(iam.unread_tag_policy_sets(&session).await, [Vec::new()]);
}

#[tokio::test]
async fn a_policy_claim_naming_a_stored_policy_is_a_candidate_for_the_tag_lookup() {
    let iam = reader_with_reports_policy().await;
    policy_claim_provider(&iam);
    let session = session_credential("web-identity-subject", Map::from_iter([("policy".to_owned(), json!("read-reports"))]));
    assert_eq!(
        iam.policy_sets_for_explicit_deny(&session).await,
        [vec![report_policy()]]
    );
    assert_eq!(iam.unread_tag_policy_sets(&session).await, [vec![report_policy()]]);
}

#[tokio::test]
async fn a_request_is_denied_when_the_mapping_of_a_group_cannot_be_read() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    // The store must know the group: in the internal IDP mode a group it does not know grants no
    // policy, so its mapping is never read (policy_db_get_groups).
    let groups: &dyn GroupAdministration = &iam;
    groups.add_users_to_group(&ctx, "auditors", vec!["report-reader".to_owned()]).await.unwrap();
    stored_client(&iam)
        .put(&get_mapped_policy_path("auditors", REG_USER, true), b"{", None)
        .await
        .unwrap();
    let mut args = get_report("report-reader", "reports");
    args.groups = vec!["auditors".to_owned()];
    assert!(iam.policy_db_get("report-reader", &args.groups).await.is_err());
    assert!(!iam.is_allowed_locally(args.clone()).await);
    assert!(!iam.is_allowed(args).await);
}

#[tokio::test]
async fn a_credential_of_a_group_whose_mapping_cannot_be_read_has_no_policy_set_at_all() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    add_reader(&iam, &ctx).await;
    let groups: &dyn GroupAdministration = &iam;
    // The store must know the group, but the reader must not belong to it: a user who does has that
    // mapping read for them by policy_db_get itself, before the groups of the credential are reached.
    let users: &dyn UserAdministration = &iam;
    users.create_user(&ctx, "audit-reader", admin_types::AddOrUpdateUserReq {
        secret_key: "unit-audit-reader-key".to_owned(),
        status: admin_types::ACCOUNT_ENABLED,
        ..Default::default()
    }).await.unwrap();
    groups.add_users_to_group(&ctx, "auditors", vec!["audit-reader".to_owned()]).await.unwrap();
    stored_client(&iam)
        .put(&get_mapped_policy_path("auditors", REG_USER, true), b"{", None)
        .await
        .unwrap();
    let mut session = session_credential("report-reader", Map::new());
    session.groups = vec!["auditors".to_owned()];
    assert!(
        iam.policy_sets_for_explicit_deny(&session).await.is_empty(),
        "the mapping of a group the session belongs to cannot be read, so no policy set of it can be trusted",
    );
    assert_eq!(
        iam.unread_tag_policy_sets(&session).await,
        [Vec::new()],
        "the tag lookup reads only the cache, and the cache holds no mapping to be wrong about",
    );
}
