use s3lite_services::cmd::*;
use crate::common::ctx;
use crate::iam_directory::directory_mappings::identity_line;
use crate::server::{Setup, TestServer};
use s3lite_services::internal::auth;
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, ALICE, SVC_PW};
use s3lite_time::Timestamp;
use std::time::Duration;

fn credentials(access_key: &str, session_token: &str, expiration: Timestamp, claims: &[(&str, &str)]) -> UserIdentity {
    let claims = claims.iter().map(|(name, value)| (name.to_string(), serde_json::json!(value))).collect();
    UserIdentity { version: 1, credentials: auth::Credentials { access_key: access_key.into(), secret_key: format!("{access_key}-secret-key"), session_token: session_token.into(), expiration, parent_user: ALICE.into(), claims, ..Default::default() }, ..Default::default() }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn credentials_that_expired_or_whose_token_cannot_be_read_are_left_out_of_the_refresh_of_the_groups() {
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, config_lines: vec![identity_line(&directory.addr(), SVC_PW)], ..Default::default() };
    let node = TestServer::start_with("dir-index", setup).await;
    let iam = node.iam();
    let hour = Duration::from_secs(3600);
    {
        let store = iam.store();
        let mut cache = store.lock().await;
        cache.iam_sts_accounts_map.insert("sts-expired".into(), credentials("sts-expired", "token", Timestamp::now() - hour, &[]));
        cache.iam_sts_accounts_map.insert("sts-tokenless".into(), credentials("sts-tokenless", "", Timestamp::now() + hour, &[]));
        cache.iam_sts_accounts_map.insert("sts-garbage".into(), credentials("sts-garbage", "not-a-token", Timestamp::now() + hour, &[]));
        cache.iam_users_map.insert("svc-garbage".into(), credentials("svc-garbage", "not-a-token", Timestamp::now() + hour, &[("sa-policy", "inherited-policy")]));
    }

    iam.update_group_memberships_for_ldap(&ctx()).await;

    assert_eq!(iam.store().get_sts_and_service_accounts().len(), 4, "none of them was touched");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_users_of_the_directory_are_the_mapped_users_that_are_names_in_it() {
    let directory = LdapServer::dir(standard_directory::standard());
    let setup = Setup { pools: 1, config_lines: vec![identity_line(&directory.addr(), SVC_PW)], ..Default::default() };
    let node = TestServer::start_with("dir-list-users", setup).await;
    let iam = node.iam();
    for name in [ALICE, "not-a-dn"] {
        iam.policy_db_set(&ctx(), MappedPolicyKey { name, user_type: STS_USER, is_group: false }, "readonly").await.unwrap();
    }

    let users = iam.list_ldap_users(&ctx()).await.unwrap();

    assert_eq!(users.keys().cloned().collect::<Vec<_>>(), vec![ALICE.to_string()]);
}
