//! IAM with an OpenID provider that knows its users (Keycloak): what a node does to the service accounts of the users
//! the provider says are gone when it starts.
use s3lite_services::cmd::IdentityProviderSettings;
use crate::common::ctx;
use crate::memory_etcd::MemoryEtcd;
use crate::server::{Setup, TestServer};
use s3lite_services::cmd::NewServiceAccountOpts;
use s3lite_testkit::oidc_provider::Idp;
use std::time::Duration;

fn provider_line(idp: &Idp) -> String {
    format!("identity_openid config_url={} client_id=cid client_secret=sec role_policy=readonly vendor=keycloak keycloak_admin_url={}/admin keycloak_realm=myrealm", idp.config_url(), idp.srv.base())
}

async fn start_node(tag: &str, etcd: &MemoryEtcd, idp: &Idp, refresh_interval: Option<Duration>) -> TestServer {
    let setup = Setup { pools: 1, etcd: Some(etcd.client("s3lite/")), refresh_interval, config_lines: vec![provider_line(idp)], ..Default::default() };
    TestServer::start_with(tag, setup).await
}

/// The users of the tests: the provider knows the first, does not know the second, cannot tell about the third, and the
/// fourth has no role in its claims, so the provider has no say about it.
const USERS: [(&str, &str, bool); 4] = [("present-user", "present", true), ("missing-user", "missing", true), ("partial-user", "partial", true), ("claim-user", "claim", false)];
const STAYING: [&str; 3] = ["present-user", "partial-user", "claim-user"];

/// The first node, which holds on to the IAM data, and the service accounts of the four users in it: the key of each by the
/// name of its user.
async fn seed_accounts(etcd: &MemoryEtcd, idp: &Idp) -> (TestServer, Vec<(&'static str, String)>) {
    let before = start_node("oidc-before", etcd, idp, None).await;
    let iam = before.iam();
    let role_arn = iam.open_id_config().read().provider_cfgs["_"].get_role_arn();
    let mut keys = Vec::new();
    for (parent, subject, role) in USERS {
        let mut claims = serde_json::Map::new();
        claims.insert("sub".to_string(), serde_json::json!(subject));
        if role {
            claims.insert("roleArn".to_string(), serde_json::json!(role_arn));
        }
        let access_key = format!("svc-of-{parent}");
        let options = NewServiceAccountOpts { access_key: access_key.clone(), secret_key: format!("{access_key}-secret"), claims, ..Default::default() };
        iam.new_service_account(&ctx(), parent, Vec::new(), options).await.expect("the service account");
        keys.push((parent, access_key));
    }
    drop(iam);
    (before, keys)
}

fn key_of(keys: &[(&str, String)], parent: &str) -> String {
    keys.iter().find(|(name, _)| *name == parent).map(|(_, key)| key.clone()).expect("a key")
}

/// How often the provider was asked about the user with the subject.
fn asked_about(idp: &Idp, subject: &str) -> usize {
    idp.srv.requests_to(&format!("/admin/realms/myrealm/users/{subject}")).len()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_that_starts_drops_the_service_accounts_of_users_the_provider_no_longer_knows() {
    let idp = Idp::start();
    let etcd = MemoryEtcd::new();
    let (_first, keys) = seed_accounts(&etcd, &idp).await;

    let after = start_node("oidc-after", &etcd, &idp, Some(Duration::from_secs(1))).await;
    let iam = after.iam();
    let gone = key_of(&keys, "missing-user");
    for _ in 0..300 {
        if !iam.get_user(&ctx(), &gone).await.1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    assert!(!iam.get_user(&ctx(), &gone).await.1, "the provider does not know the user any more: its service account is dropped");
    for parent in STAYING {
        assert!(iam.get_user(&ctx(), &key_of(&keys, parent)).await.1, "{parent} stays: the provider knows it, cannot tell, or has no say");
    }
    assert!(asked_about(&idp, "missing") > 0, "the provider was asked about the user by its subject");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_provider_whose_answers_make_no_sense_makes_a_node_drop_nobody() {
    let idp = Idp::start();
    let etcd = MemoryEtcd::new();
    let (_first, keys) = seed_accounts(&etcd, &idp).await;

    idp.state.lock().unwrap().kc_user = serde_json::json!("garbage");
    let asked = asked_about(&idp, "present");
    let doubtful = start_node("oidc-doubtful", &etcd, &idp, Some(Duration::from_secs(1))).await;
    for _ in 0..300 {
        if asked_about(&idp, "present") > asked {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(asked_about(&idp, "present") > asked, "the new node asked the provider again");
    tokio::time::sleep(Duration::from_millis(500)).await;
    for parent in STAYING {
        assert!(doubtful.iam().get_user(&ctx(), &key_of(&keys, parent)).await.1, "{parent} stays when the provider cannot tell");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_openid_details_of_an_access_key_are_read_from_its_claims_by_the_configuration_that_names_its_role() {
    use s3lite_services::cmd::{AuthCtx, get_open_id_info_from_claims_with, populate_provider_info_from_claims};
    use s3lite_services::admin_types::{InfoAccessKeyResp, OPEN_ID_PROVIDER};
    use std::collections::HashMap;
    let idp = Idp::start();
    let server = start_node("oidc-info", &MemoryEtcd::new(), &idp, None).await;
    let role_arn = server.iam().open_id_config().read().provider_cfgs["_"].get_role_arn();
    let auth = AuthCtx::of(server.app);
    let claims: HashMap<String, serde_json::Value> = HashMap::from([("roleArn".to_string(), serde_json::json!(role_arn)), ("sub".to_string(), serde_json::json!("subject-9"))]);

    let info = get_open_id_info_from_claims_with(&auth, &claims);
    assert_eq!(info.config_name, "_");
    assert_eq!(info.user_id, "subject-9", "the user is known by its subject unless the configuration names another claim");
    let mut response = InfoAccessKeyResp::default();
    populate_provider_info_from_claims(&auth, &claims, OPEN_ID_PROVIDER, &mut response);
    assert_eq!(response.open_id_specific_info.config_name, "_");
    assert!(get_open_id_info_from_claims_with(&auth, &HashMap::new()).config_name.is_empty(), "claims without a role name no configuration");
}
