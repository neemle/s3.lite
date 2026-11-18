//! The identity provider configs of the admin API (`/api/v1/identity-providers/{type}/{name}`): which types exist, what a
//! config needs to be accepted, and what a listing and a read show of a provider that is not configured.
use super::server::{Reply, TestServer};

fn message(reply: &Reply) -> String {
    serde_json::from_slice::<serde_json::Value>(&reply.body).ok().and_then(|body| body["error"].as_str().map(str::to_string)).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_openid_and_ldap_are_identity_provider_types() {
    let server = TestServer::start("idp-types").await;
    for (method, path) in [("GET", "/api/v1/identity-providers/nosuch"), ("GET", "/api/v1/identity-providers/nosuch/x"), ("DELETE", "/api/v1/identity-providers/nosuch/x")] {
        let reply = server.send(server.call(method, path)).await;
        assert_eq!(reply.status, 400, "{method} {path}: {}", reply.text());
    }
    let added = server.put("/api/v1/identity-providers/nosuch/x", "a=b").await;
    assert_eq!(added.status, 400, "{}", added.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_provider_that_is_not_configured_lists_the_default_and_has_no_named_config() {
    let server = TestServer::start("idp-empty").await;
    for provider in ["openid", "ldap"] {
        let listed = server.get(&format!("/api/v1/identity-providers/{provider}")).await;
        assert_eq!(listed.status, 200, "{}", listed.text());
        assert_eq!(listed.json(), serde_json::json!([{"type": provider, "name": "_", "enabled": false}]));
    }
    let missing = server.get("/api/v1/identity-providers/openid/dex1").await;
    assert_eq!((missing.status, message(&missing).as_str()), (400, "No such named configuration target exists"));
    let default = server.get("/api/v1/identity-providers/ldap/_").await;
    assert_eq!(default.status / 100, 2, "{}", default.text());
    let removed = server.delete("/api/v1/identity-providers/openid/dex1").await;
    assert_eq!(removed.status / 100, 4, "{}", removed.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_is_created_once_and_updated_only_when_it_exists() {
    let server = TestServer::start("idp-create").await;
    let update_missing = server.post("/api/v1/identity-providers/openid/dex1", "client_id=a").await;
    assert_eq!(update_missing.status, 400, "{}", update_missing.text());
    let named_ldap = server.put("/api/v1/identity-providers/ldap/second", "server_addr=localhost:389").await;
    assert_eq!(named_ldap.status, 400, "{}", named_ldap.text());
    let unreachable = server.put("/api/v1/identity-providers/openid/dex1", "client_id=abc client_secret=secret config_url=http://127.0.0.1:1/.well-known/openid-configuration claim_name=policy").await;
    assert_eq!(unreachable.status / 100, 4, "{}", unreachable.text());
    let ldap_incomplete = server.put("/api/v1/identity-providers/ldap/_", "server_addr=localhost:1 server_insecure=on").await;
    assert_eq!(ldap_incomplete.status / 100, 4, "{}", ldap_incomplete.text());
    let not_a_pair = server.put("/api/v1/identity-providers/ldap/_", "this is not a key value text").await;
    assert_eq!(not_a_pair.status / 100, 4, "{}", not_a_pair.text());
}
