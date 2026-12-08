use super::ldap_credential_index::LdapCredentialIndex;
use super::test_support::{OutageRecords, iam_over_client, local_iam, stored_client, stored_iam, stored_iam_for};
use crate::internal::auth;
use crate::pkg::{go_ldap, ldap};
use crate::*;
use s3lite_ctx::Ctx;
use s3lite_etcd::EtcdClient;
use s3lite_ports::cmd::iam_cache::IamReplicationAt;
use s3lite_time::Timestamp;
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const LDAP_BASE: &str = "ou=people,dc=example";
const PARENT: &str = "uid=auditor,ou=people,dc=example";
const ACTUAL_DN: &str = "uid=Auditor,ou=People,dc=Example";
const SA_SECRET: &str = "unit-ldap-service-secret";

fn directory_base(iam: &IAMSys) {
    iam.ldap_config.write().ldap.user_dn_search_base_dist_names = vec![ldap::BaseDNInfo {
        original: LDAP_BASE.to_owned(),
        server_dn: LDAP_BASE.to_owned(),
        parsed: go_ldap::parse_dn(LDAP_BASE).unwrap(),
    }];
}

fn future() -> i64 {
    Timestamp::now().0.timestamp() + 900
}

// A service-account credential whose session token was signed with token_secret.
fn directory_service_account(iam: &IAMSys, access_key: &str, token_secret: &str) -> auth::Credentials {
    let mut claims = serde_json::Map::from_iter([
        ("exp".to_owned(), json!(future())),
        (LDAP_USER_N.to_owned(), json!("auditor")),
        (LDAP_ACTUAL_USER.to_owned(), json!(ACTUAL_DN)),
    ]);
    let active_secret = iam.auth.active_cred().read().secret_key.clone();
    let mut cred = auth::create_new_credentials_with_metadata(access_key, SA_SECRET, &mut claims, token_secret).unwrap();
    cred.parent_user = PARENT.to_owned();
    cred.claims.insert(iam_policy_claim_name_sa(), json!("inherited-policy"));
    assert!(!active_secret.is_empty());
    cred
}

#[test]
fn a_credential_without_a_session_token_carries_no_directory_names() {
    let iam = local_iam();
    let cred = auth::Credentials { access_key: "ldap-names-key".to_owned(), secret_key: SA_SECRET.to_owned(), parent_user: PARENT.to_owned(), ..Default::default() };
    assert_eq!(iam.ldap_user_names(&cred), None);
}

#[test]
fn a_service_account_token_signed_with_the_root_secret_is_still_read_by_the_fallback() {
    let iam = local_iam();
    let root_secret = iam.auth.active_cred().read().secret_key.clone();
    let cred = directory_service_account(&iam, "ldap-root-signed", &root_secret);
    assert_eq!(iam.ldap_user_names(&cred), Some(("auditor".to_owned(), ACTUAL_DN.to_owned())));
}

#[test]
fn a_service_account_token_signed_with_another_secret_is_skipped() {
    let iam = local_iam();
    let cred = directory_service_account(&iam, "ldap-foreign-signed", "unit-foreign-signing-secret");
    assert_eq!(iam.ldap_user_names(&cred), None);
}

#[test]
fn a_temporary_credential_is_read_with_the_token_signing_key_of_the_deployment() {
    let iam = local_iam();
    let root_secret = iam.auth.active_cred().read().secret_key.clone();
    let mut claims = serde_json::Map::from_iter([
        ("exp".to_owned(), json!(future())),
        (PARENT_CLAIM.to_owned(), json!(PARENT)),
        (LDAP_USER_N.to_owned(), json!("auditor")),
        (LDAP_ACTUAL_USER.to_owned(), json!(ACTUAL_DN)),
    ]);
    let mut cred = auth::create_new_credentials_with_metadata("ldap-temp-key", "unit-ldap-temp-secret", &mut claims, &root_secret).unwrap();
    cred.parent_user = PARENT.to_owned();
    assert!(cred.is_temp() && !cred.is_service_account());
    assert_eq!(iam.ldap_user_names(&cred), Some(("auditor".to_owned(), ACTUAL_DN.to_owned())));
}

#[test]
fn a_session_token_without_the_directory_claims_is_skipped() {
    let iam = local_iam();
    let root_secret = iam.auth.active_cred().read().secret_key.clone();
    let mut claims = serde_json::Map::from_iter([("exp".to_owned(), json!(future()))]);
    let cred = auth::create_new_credentials_with_metadata("ldap-nameless-key", "unit-ldap-nameless-secret", &mut claims, &root_secret).unwrap();
    assert_eq!(iam.ldap_user_names(&cred), None);
}

#[test]
fn only_unexpired_directory_credentials_with_names_are_indexed() {
    let iam = local_iam();
    directory_base(&iam);

    let named = directory_service_account(&iam, "ldap-indexed-key", SA_SECRET);

    let mut expired_claims = serde_json::Map::from_iter([
        ("exp".to_owned(), json!(Timestamp::now().0.timestamp() - 60)),
        (LDAP_USER_N.to_owned(), json!("auditor")),
        (LDAP_ACTUAL_USER.to_owned(), json!(ACTUAL_DN)),
    ]);
    let mut expired = auth::create_new_credentials_with_metadata("ldap-expired-key", SA_SECRET, &mut expired_claims, SA_SECRET).unwrap();
    expired.parent_user = PARENT.to_owned();
    expired.claims.insert(iam_policy_claim_name_sa(), json!("inherited-policy"));
    assert!(expired.is_expired());

    let mut outside_claims = expired_claims.clone();
    outside_claims.insert("exp".to_owned(), json!(future()));
    let mut outside = auth::create_new_credentials_with_metadata("ldap-outside-key", SA_SECRET, &mut outside_claims, SA_SECRET).unwrap();
    outside.parent_user = "uid=outsider,ou=other,dc=example".to_owned();
    outside.claims.insert(iam_policy_claim_name_sa(), json!("inherited-policy"));

    let mut nameless = expired_claims.clone();
    nameless.insert("exp".to_owned(), json!(future()));
    nameless.remove(LDAP_USER_N);
    let mut nameless = auth::create_new_credentials_with_metadata("ldap-nameless-parent", SA_SECRET, &mut nameless, SA_SECRET).unwrap();
    nameless.parent_user = PARENT.to_owned();
    nameless.claims.insert(iam_policy_claim_name_sa(), json!("inherited-policy"));

    let index: LdapCredentialIndex = iam.index_ldap_credentials(&[expired, outside, nameless, named.clone()]);

    assert_eq!(index.actual_dns, [ACTUAL_DN]);
    assert_eq!(index.username_by_actual_dn[ACTUAL_DN], "auditor");
    assert_eq!(index.parent_by_actual_dn[ACTUAL_DN], PARENT);
    assert_eq!(index.credentials_by_parent.keys().collect::<Vec<_>>(), [&PARENT.to_owned()]);
    assert_eq!(index.credentials_by_parent[PARENT][0].access_key, "ldap-indexed-key");
}

#[tokio::test]
async fn a_parent_whose_token_carries_an_empty_subject_is_asked_about_by_its_stored_dn() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    directory_base(&iam);
    let root_secret = iam.auth.active_cred().read().secret_key.clone();
    let mut claims = serde_json::Map::from_iter([
        ("exp".to_owned(), json!(future())),
        (PARENT_CLAIM.to_owned(), json!(PARENT)),
        (SUB_CLAIM.to_owned(), json!("")),
    ]);
    let mut cred = auth::create_new_credentials_with_metadata("ldap-empty-subject", "unit-ldap-empty-secret", &mut claims, &root_secret).unwrap();
    cred.parent_user = PARENT.to_owned();
    iam.set_temp_user(&ctx, "ldap-empty-subject", cred, "").await.unwrap();

    let parents = iam.store().get_all_parent_users();
    assert_eq!(parents[PARENT].sub_claim_value, "");

    iam.purge_ldap_credentials_with(&ctx, |_, names| {
        assert_eq!(names, [PARENT]);
        Ok(Vec::new())
    }).await;
    assert!(iam.store().get_user("ldap-empty-subject").1);
}

#[tokio::test]
async fn a_key_that_is_not_a_service_account_is_left_alone_by_the_service_account_deletion() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    iam.create_user(&ctx, "builtin-not-service", admin_types::AddOrUpdateUserReq { secret_key: "unit-builtin-not-service-key".to_owned(), ..Default::default() }).await.unwrap();

    iam.delete_service_account(&ctx, "builtin-not-service", false).await.unwrap();
    assert!(iam.store().get_user("builtin-not-service").1);
    iam.delete_service_account(&ctx, "never-stored-key", false).await.unwrap();
}

#[tokio::test]
async fn a_replicated_deletion_removes_the_record_even_when_this_node_never_had_it() {
    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background().with_value(IamReplicationAt(Timestamp::now()));
    iam.delete_service_account(&ctx, "never-stored-key", false).await.unwrap();
}

#[tokio::test]
async fn a_temporary_account_is_loaded_from_storage_when_this_node_cache_misses_it() {
    let writer = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let reader = iam_over_client(stored_client(&writer), SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let root_secret = writer.auth.active_cred().read().secret_key.clone();
    let mut claims = serde_json::Map::from_iter([
        ("exp".to_owned(), json!(future())),
        (PARENT_CLAIM.to_owned(), json!("builtin-parent".to_owned())),
    ]);
    let mut cred = auth::create_new_credentials_with_metadata("late-temp-key", "unit-late-temp-secret", &mut claims, &root_secret).unwrap();
    cred.parent_user = "builtin-parent".to_owned();
    writer.set_temp_user(&ctx, "late-temp-key", cred, "").await.unwrap();

    assert!(!reader.store().get_user("late-temp-key").1);
    let (identity, _) = reader.get_temporary_account(&ctx, "late-temp-key").await.unwrap();
    assert_eq!(identity.access_key, "late-temp-key");
    assert!(identity.secret_key.is_empty() && identity.session_token.is_empty());
}

#[tokio::test]
async fn a_storage_outage_keeps_the_credential_and_its_groups_untouched() {
    let records = Arc::new(OutageRecords::default());
    let iam = iam_over_client(Arc::new(EtcdClient::with_backend(records.clone(), "test/")), LDAP_USERS_SYS_TYPE).await;
    let ctx = Ctx::background();
    directory_base(&iam);
    let options = NewServiceAccountOpts {
        access_key: "ldap-refresh-key".to_owned(),
        secret_key: SA_SECRET.to_owned(),
        claims: serde_json::Map::from_iter([
            (LDAP_USER_N.to_owned(), json!("auditor")),
            (LDAP_ACTUAL_USER.to_owned(), json!(ACTUAL_DN)),
        ]),
        ..Default::default()
    };
    iam.new_service_account(&ctx, PARENT, vec!["cn=former-team,ou=groups,dc=example".to_owned()], options).await.unwrap();

    records.refusing.store(true, Ordering::Relaxed);
    iam.update_ldap_group_memberships_with(&ctx, |_, dns, _| {
        assert_eq!(dns, [ACTUAL_DN]);
        Ok(std::collections::HashMap::from([(ACTUAL_DN.to_owned(), crate::s3_client::pkg::set::create_string_set(["cn=auditors,ou=groups,dc=example"]))]))
    }).await;
    records.refusing.store(false, Ordering::Relaxed);

    let (identity, _) = iam.get_service_account_identity(&ctx, "ldap-refresh-key").await.unwrap();
    assert_eq!(identity.credentials.groups, ["cn=former-team,ou=groups,dc=example"]);
}