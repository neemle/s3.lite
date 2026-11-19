//! The user provider of an access key: which internal user name a provider and a user name stand for, and what the
//! provider specific part of the access key info says.
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, InfoAccessKeyResp};
use s3lite_services::cmd::*;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;

const DN: &str = "uid=alice,ou=people,dc=example,dc=org";

async fn internal_name(server: &TestServer, provider: &str, user: &str, validate: bool) -> anyhow::Result<String> {
    get_user_with_provider_with(&AuthCtx::of(server.app), &Ctx::background(), provider, user, validate).await
}

fn error_text(result: anyhow::Result<String>) -> String {
    result.map(|name| format!("accepted {name}")).unwrap_or_else(|error| error.to_string())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_builtin_user_is_its_own_internal_name_and_must_exist_when_validated() {
    let server = TestServer::start("provider-builtin").await;
    server.add_user("alice-key", "alice-secret-1", None).await;
    assert_eq!(internal_name(&server, admin_types::BUILTIN_PROVIDER, "alice-key", true).await.unwrap(), "alice-key");
    assert_eq!(internal_name(&server, admin_types::BUILTIN_PROVIDER, "nobody", false).await.unwrap(), "nobody");
    let missing = error_text(internal_name(&server, admin_types::BUILTIN_PROVIDER, "nobody", true).await);
    assert!(missing.to_lowercase().contains("user"), "{missing}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_the_node_does_not_know_is_not_allowed() {
    let server = TestServer::start("provider-unknown").await;
    let refused = error_text(internal_name(&server, "custom", "alice", false).await);
    assert!(refused.to_lowercase().contains("not allowed"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn ldap_users_need_an_ldap_node() {
    let server = TestServer::start("provider-ldap-off").await;
    let refused = error_text(internal_name(&server, admin_types::LDAP_PROVIDER, DN, false).await);
    assert!(refused.to_lowercase().contains("not allowed"), "{refused}");
}

#[tokio::test(flavor = "multi_thread")]
async fn on_an_ldap_node_an_unknown_user_is_accepted_only_as_an_unvalidated_distinguished_name() {
    let server = TestServer::start("provider-ldap-on").await;
    let iam_sys = server.app.iam.iam_sys.read().clone().expect("iam");
    iam_sys.set_users_sys_type(LDAP_USERS_SYS_TYPE.to_string());
    assert_eq!(internal_name(&server, admin_types::LDAP_PROVIDER, DN, false).await.unwrap(), DN, "a DN the directory cannot be asked about is taken as it is");
    for (user, validate) in [(DN, true), ("alice", false), ("alice", true)] {
        let refused = error_text(internal_name(&server, admin_types::LDAP_PROVIDER, user, validate).await);
        assert!(refused.to_lowercase().contains("user"), "{user} validated={validate}: {refused}");
    }
}

fn claims(pairs: &[(&str, &str)]) -> HashMap<String, serde_json::Value> {
    pairs.iter().map(|(key, value)| (key.to_string(), serde_json::json!(value))).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_provider_info_of_an_access_key_names_the_provider_and_its_specifics() {
    let server = TestServer::start("provider-info").await;
    let auth = AuthCtx::of(server.app);
    let mut ldap = InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&auth, &claims(&[(LDAP_USER, DN)]), admin_types::LDAP_PROVIDER, &mut ldap);
    assert_eq!((ldap.user_provider.as_str(), ldap.ldap_specific_info.username.as_str()), (admin_types::LDAP_PROVIDER, DN));
    let mut open_id = InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&auth, &claims(&[(ROLE_ARN_CLAIM, "arn:minio:iam:::role/unknown")]), admin_types::OPEN_ID_PROVIDER, &mut open_id);
    assert_eq!(open_id.user_provider, admin_types::OPEN_ID_PROVIDER);
    assert_eq!(open_id.open_id_specific_info.config_name, "", "no OpenID configuration answers to the role");
    let mut builtin = InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&auth, &claims(&[]), admin_types::BUILTIN_PROVIDER, &mut builtin);
    assert_eq!(builtin.user_provider, admin_types::BUILTIN_PROVIDER);
}
