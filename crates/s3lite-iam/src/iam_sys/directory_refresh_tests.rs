use super::test_support::stored_iam;
use crate::internal::config::identity::ldap::Config as LdapConfig;
use crate::pkg::{go_ldap, ldap};
use crate::s3_client::pkg::set::{StringSet, create_string_set};
use crate::*;
use s3lite_ctx::Ctx;
use serde_json::json;
use std::collections::HashMap;

const LDAP_BASE: &str = "ou=people,dc=example";
const PARENT: &str = "uid=auditor,ou=people,dc=example";
const ACTUAL_DN: &str = "uid=Auditor,ou=People,dc=Example";
const ORIGINAL_GROUP: &str = "cn=former-team,ou=groups,dc=example";
const CURRENT_GROUP: &str = "cn=auditors,ou=groups,dc=example";

fn configure_user_base(iam: &IAMSys) {
    let base = ldap::BaseDNInfo {
        original: LDAP_BASE.to_owned(),
        server_dn: LDAP_BASE.to_owned(),
        parsed: go_ldap::parse_dn(LDAP_BASE).unwrap(),
    };
    iam.ldap_config.write().ldap.user_dn_search_base_dist_names = vec![base];
}

async fn add_directory_service(iam: &IAMSys, ctx: &Ctx, key: &str) {
    let options = NewServiceAccountOpts {
        access_key: key.to_owned(),
        secret_key: "unit-directory-service-key".to_owned(),
        claims: serde_json::Map::from_iter([
            (LDAP_USER_N.to_owned(), json!("auditor")),
            (LDAP_ACTUAL_USER.to_owned(), json!(ACTUAL_DN)),
        ]),
        ..Default::default()
    };
    iam.new_service_account(ctx, PARENT, vec![ORIGINAL_GROUP.to_owned()], options).await.unwrap();
}

fn current_directory_groups(
    _: &LdapConfig, dns: &[String], names: &HashMap<String, String>,
) -> anyhow::Result<HashMap<String, StringSet>> {
    assert_eq!(dns, [ACTUAL_DN]);
    assert_eq!(names[ACTUAL_DN], "auditor");
    Ok(HashMap::from([(ACTUAL_DN.to_owned(), create_string_set([CURRENT_GROUP]))]))
}

#[tokio::test]
async fn ldap_group_refresh_updates_every_key_and_leaves_an_already_current_record_untouched() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_user_base(&iam);
    let keys = ["directory-key-a", "directory-key-b"];
    for key in keys {
        add_directory_service(&iam, &ctx, key).await;
    }
    iam.update_ldap_group_memberships_with(&ctx, current_directory_groups).await;
    for key in keys {
        let (identity, _) = iam.get_service_account_identity(&ctx, key).await.unwrap();
        assert_eq!(identity.credentials.groups, [CURRENT_GROUP]);
        assert_eq!(identity.credentials.secret_key, "unit-directory-service-key");
    }

    let before = iam.get_service_account_identity(&ctx, keys[0]).await.unwrap().0.updated_at;
    iam.update_ldap_group_memberships_with(&ctx, current_directory_groups).await;
    let after = iam.get_service_account_identity(&ctx, keys[0]).await.unwrap().0.updated_at;
    assert_eq!(before, after);
}

#[tokio::test]
async fn ldap_revalidation_uses_the_directory_spelling_and_revokes_departed_credentials() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_user_base(&iam);
    add_directory_service(&iam, &ctx, "directory-key").await;
    let local = NewServiceAccountOpts {
        access_key: "local-service".to_owned(),
        secret_key: "unit-local-service-key".to_owned(),
        ..Default::default()
    };
    iam.new_service_account(&ctx, "local-reader", Vec::new(), local).await.unwrap();
    iam.purge_ldap_credentials_with(&ctx, |_, names| {
        assert_eq!(names, [ACTUAL_DN]);
        Ok(vec![PARENT.to_owned()])
    }).await;
    assert!(iam.list_service_accounts(&ctx, PARENT).await.unwrap().is_empty());
    assert_eq!(iam.list_service_accounts(&ctx, "local-reader").await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_directory_outage_preserves_current_memberships_and_credentials() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    configure_user_base(&iam);
    add_directory_service(&iam, &ctx, "directory-key").await;
    iam.update_group_memberships_for_ldap(&ctx).await;
    iam.purge_expired_credentials_for_ldap(&ctx).await;
    let (identity, _) = iam.get_service_account_identity(&ctx, "directory-key").await.unwrap();
    assert_eq!(identity.credentials.groups, [ORIGINAL_GROUP]);
    assert_eq!(identity.credentials.parent_user, PARENT);
    assert_eq!(iam.list_service_accounts(&ctx, PARENT).await.unwrap().len(), 1);
}

#[tokio::test]
async fn external_sso_revalidation_revokes_only_the_confirmed_disabled_parent() {
    use super::test_support::stored_iam_for;
    use crate::internal::{arn, auth};
    use s3lite_time::Timestamp;

    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let role = arn::new_iam_role_arn("reports", "us-east-1").unwrap().string();
    let secret = iam.auth.active_cred().read().secret_key.clone();
    let expires = Timestamp::now().0.timestamp() + 900;
    for (key, parent, subject) in [
        ("sso-active-key", "sso-active", "active-subject"),
        ("sso-disabled-key", "sso-disabled", "disabled-subject"),
        ("sso-unknown-key", "sso-unknown", "unknown-subject"),
    ] {
        let mut claims = serde_json::Map::from_iter([
            ("exp".into(), json!(expires)),
            (PARENT_CLAIM.into(), json!(parent)),
            (SUB_CLAIM.into(), json!(subject)),
            (ROLE_ARN_CLAIM.into(), json!(role)),
        ]);
        let mut credentials = auth::create_new_credentials_with_metadata(key, "unit-sso-session-secret", &mut claims, &secret).unwrap();
        credentials.parent_user = parent.into();
        iam.set_temp_user(&ctx, key, credentials, "").await.unwrap();
    }

    iam.purge_expired_credentials_for_external_sso(&ctx).await;
    assert!(iam.store().get_user("sso-active-key").1);
    assert!(iam.store().get_user("sso-disabled-key").1);
    assert!(iam.store().get_user("sso-unknown-key").1);

    iam.purge_external_sso_credentials_with(&ctx, async |_, requested_role, subject| {
        assert_eq!(requested_role, role);
        match subject {
            "active-subject" => Ok(true),
            "disabled-subject" => Ok(false),
            "unknown-subject" => Err(anyhow::anyhow!("identity provider temporarily unavailable")),
            _ => panic!("unexpected subject {subject}"),
        }
    }).await;

    assert!(iam.store().get_user("sso-active-key").1);
    assert!(!iam.store().get_user("sso-disabled-key").1);
    assert!(iam.store().get_user("sso-unknown-key").1);
    let (_, claims) = iam.get_account_with_claims(&ctx, "sso-active-key").await.unwrap();
    assert_eq!(claims.lookup(SUB_CLAIM), ("active-subject".to_owned(), true));
    assert!(iam.get_temporary_account(&ctx, "sso-disabled-key").await.is_err());
}
