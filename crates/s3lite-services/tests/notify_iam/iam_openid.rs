//! IAM with an OpenID provider that knows its users (Keycloak): what a node does to the service accounts of the users
//! the provider says are gone when it starts.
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_node_that_starts_drops_the_service_accounts_of_users_the_provider_no_longer_knows() {
    let idp = Idp::start();
    let etcd = MemoryEtcd::new();
    let before = start_node("oidc-before", &etcd, &idp, None).await;
    let iam = before.iam();
    let role_arn = iam.open_id_config.read().provider_cfgs["_"].get_role_arn();
    let mut keys = Vec::new();
    for (parent, subject, role) in [("present-user", "present", true), ("missing-user", "missing", true), ("partial-user", "partial", true), ("claim-user", "claim", false)] {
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
    let key_of = |parent: &str| keys.iter().find(|(name, _)| *name == parent).map(|(_, key)| key.clone()).expect("a key");

    let after = start_node("oidc-after", &etcd, &idp, Some(Duration::from_secs(1))).await;
    let iam = after.iam();
    let gone = key_of("missing-user");
    for _ in 0..300 {
        if !iam.get_user(&ctx(), &gone).await.1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    assert!(!iam.get_user(&ctx(), &gone).await.1, "the provider does not know the user any more: its service account is dropped");
    for parent in ["present-user", "partial-user", "claim-user"] {
        assert!(iam.get_user(&ctx(), &key_of(parent)).await.1, "{parent} stays: the provider knows it, cannot tell, or has no say");
    }
    assert!(!idp.srv.requests_to("/admin/realms/myrealm/users/missing").is_empty(), "the provider was asked about the user by its subject");

    // a provider whose answers make no sense: nobody is dropped on a doubt
    idp.state.lock().unwrap().kc_user = serde_json::json!("garbage");
    let asked = idp.srv.requests_to("/admin/realms/myrealm/users/present").len();
    let doubtful = start_node("oidc-doubtful", &etcd, &idp, Some(Duration::from_secs(1))).await;
    for _ in 0..300 {
        if idp.srv.requests_to("/admin/realms/myrealm/users/present").len() > asked {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(idp.srv.requests_to("/admin/realms/myrealm/users/present").len() > asked, "the new node asked the provider again");
    tokio::time::sleep(Duration::from_millis(500)).await;
    for parent in ["present-user", "partial-user", "claim-user"] {
        assert!(doubtful.iam().get_user(&ctx(), &key_of(parent)).await.1, "{parent} stays when the provider cannot tell");
    }
}
