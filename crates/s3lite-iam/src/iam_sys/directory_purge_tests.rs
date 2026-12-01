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
