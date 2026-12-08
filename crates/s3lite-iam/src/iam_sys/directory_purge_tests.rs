use super::test_support::stored_iam;
use crate::pkg::{go_ldap, ldap};
use crate::*;
use s3lite_ctx::Ctx;
use serde_json::json;

const LDAP_BASE: &str = "ou=people,dc=example";
const PARENT: &str = "uid=auditor,ou=people,dc=example";
const ACTUAL_DN: &str = "uid=Auditor,ou=People,dc=Example";
const ORIGINAL_GROUP: &str = "cn=former-team,ou=groups,dc=example";

#[tokio::test]
async fn a_directory_that_cannot_be_reached_leaves_every_credential_and_group_alone() {
    let iam = stored_iam().await;
    let ctx = Ctx::background();
    let base = ldap::BaseDNInfo {
        original: LDAP_BASE.to_owned(),
        server_dn: LDAP_BASE.to_owned(),
        parsed: go_ldap::parse_dn(LDAP_BASE).unwrap(),
    };
    iam.ldap_config.write().ldap.user_dn_search_base_dist_names = vec![base];
    let options = NewServiceAccountOpts {
        access_key: "directory-key".to_owned(),
        secret_key: "unit-directory-service-key".to_owned(),
        claims: serde_json::Map::from_iter([
            (LDAP_USER_N.to_owned(), json!("auditor")),
            (LDAP_ACTUAL_USER.to_owned(), json!(ACTUAL_DN)),
        ]),
        ..Default::default()
    };
    iam.new_service_account(&ctx, PARENT, vec![ORIGINAL_GROUP.to_owned()], options).await.unwrap();

    {
        let mut settings = iam.ldap_config.write();
        settings.ldap.enabled = true;
        settings.ldap.srv_record_name = String::new();
        settings.ldap.server_addr = "directory:example:636".to_owned();
    }

    iam.purge_departed_identities(&ctx).await;

    let (identity, _) = iam.get_service_account_identity(&ctx, "directory-key").await.unwrap();
    assert_eq!(identity.credentials.groups, [ORIGINAL_GROUP], "an unreachable directory revokes nothing");
    assert_eq!(identity.credentials.parent_user, PARENT);
    assert_eq!(iam.list_service_accounts(&ctx, PARENT).await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_vendor_provider_that_cannot_confirm_a_user_leaves_the_single_sign_on_key_alone() {
    use super::test_support::stored_iam_for;
    use crate::internal::config::identity::openid;
    use crate::internal::{arn, auth};
    use s3lite_time::Timestamp;
    use std::sync::Arc;

    let iam = stored_iam_for(SRV_USERS_SYS_TYPE.get()).await;
    let ctx = Ctx::background();
    let role = arn::new_iam_role_arn("reports", "us-east-1").unwrap();
    let vendor = openid::provider::KeycloakProvider::new(
        "http://directory.example:8080/admin",
        "master",
        "http://directory.example:8080/realms/master/protocol/openid-connect/token",
        Default::default(),
    ).unwrap();
    {
        let mut settings = iam.open_id_config.write();
        settings.enabled = true;
        settings.arn_provider_cfgs_map.insert(role.clone(), Arc::new(openid::ProviderCfg {
            role_arn: role.clone(),
            provider: Some(Arc::new(vendor)),
            ..Default::default()
        }));
    }
    assert!(iam.open_id_config.read().provider_enabled(), "a configuration with a vendor provider is purged against it");

    let secret = iam.auth.active_cred().read().secret_key.clone();
    let mut claims = serde_json::Map::from_iter([
        ("exp".into(), json!(Timestamp::now().unix() + 900)),
        (PARENT_CLAIM.into(), json!("sso-auditor")),
        (SUB_CLAIM.into(), json!("")),
        (ROLE_ARN_CLAIM.into(), json!(role.string())),
    ]);
    let mut credentials = auth::create_new_credentials_with_metadata("sso-key", "unit-sso-session-secret", &mut claims, &secret).unwrap();
    credentials.parent_user = "sso-auditor".into();
    iam.set_temp_user(&ctx, "sso-key", credentials, "").await.unwrap();

    iam.purge_departed_identities(&ctx).await;

    assert!(iam.store().get_user("sso-key").1, "a vendor lookup that fails revokes nothing, the next purge retries");
}
