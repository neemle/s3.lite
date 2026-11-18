//! The configs of the identity providers that the admin API adds, updates and removes against a provider that answers: what is
//! stored and reported back, which requests are refused for the state of the config, and that a config set by the environment is
//! not removed. The change is stored for the next start: what the server runs on is the config it started with.
use super::server::{Reply, TestServer};
use s3lite_testkit::ldap_server::fake::Server as LdapServer;
use s3lite_testkit::ldap_server::standard_directory::{self, GROUPS, PEOPLE, SVC_DN, SVC_PW};
use s3lite_testkit::oidc_provider::Idp;
use serde_json::json;

fn message(reply: &Reply) -> String {
    serde_json::from_slice::<serde_json::Value>(&reply.body).ok().and_then(|body| body["error"].as_str().map(str::to_string)).unwrap_or_default()
}

fn openid_config(idp: &Idp, client_id: &str) -> String {
    format!("client_id={client_id} client_secret=secret config_url={} role_policy=readonly", idp.config_url())
}

/// The server with the OpenID configs `_` (policy claim) and `dex1` (role policy) that it started with.
async fn started_with_openid(tag: &str, idp: &Idp) -> TestServer {
    let url = idp.config_url();
    let lines = [
        format!("identity_openid config_url={url} client_id=default-client client_secret=secret claim_name=policy"),
        format!("identity_openid:dex1 config_url={url} client_id=dex1-client client_secret=secret role_policy=readonly"),
    ];
    TestServer::start_configured(tag, &lines).await
}

/// What a call answers: its status and the error message it carries.
async fn answer(server: &TestServer, method: &str, path: &str, body: &str) -> (u16, String) {
    let reply = server.send(server.call(method, path).body(body)).await;
    (reply.status, message(&reply))
}

async fn history_length(server: &TestServer) -> usize {
    let history = server.get("/api/v1/config/history").await;
    assert_eq!(history.status, 200, "{}", history.text());
    history.json().as_array().map_or(0, Vec::len)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_openid_config_is_stored_for_the_next_start_and_its_input_is_kept_in_the_history() {
    let idp = Idp::start();
    let server = TestServer::start("idp-flow-new").await;
    let before = history_length(&server).await;
    let added = server.put("/api/v1/identity-providers/openid/dex2", openid_config(&idp, "dex2-client")).await;
    assert_eq!((added.status, added.json()), (200, json!({"restart": true})), "{}", added.text());
    assert_eq!(history_length(&server).await, before + 1);
    let (status, text) = answer(&server, "GET", "/api/v1/identity-providers/openid/dex2", "").await;
    assert_eq!((status, text.as_str()), (400, "No such named configuration target exists"), "the server runs on the config it started with");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_the_server_runs_on_is_not_created_again_and_one_it_does_not_run_on_is_not_updated() {
    let idp = Idp::start();
    let server = started_with_openid("idp-flow-state", &idp).await;
    for (method, path, message) in [
        ("PUT", "/api/v1/identity-providers/openid/dex1", "An IDP configuration with the given name already exists"),
        ("PUT", "/api/v1/identity-providers/openid/_", "An IDP configuration with the given name already exists"),
        ("POST", "/api/v1/identity-providers/openid/other", "No such IDP configuration exists"),
    ] {
        let answered = answer(&server, method, path, &openid_config(&idp, "another-client")).await;
        assert_eq!(answered, (400, message.to_string()), "{method} {path}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_the_server_runs_on_is_updated_and_removed_with_the_restart_of_the_server_asked_for() {
    let idp = Idp::start();
    let server = started_with_openid("idp-flow-change", &idp).await;
    for name in ["dex1", "_"] {
        let updated = server.post(&format!("/api/v1/identity-providers/openid/{name}"), openid_config(&idp, "changed-client")).await;
        assert_eq!((updated.status, updated.json()), (200, json!({"restart": true})), "{name}: {}", updated.text());
        let removed = server.delete(&format!("/api/v1/identity-providers/openid/{name}")).await;
        assert_eq!((removed.status, removed.json()), (200, json!({"restart": true})), "{name}: {}", removed.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_config_of_the_ldap_identity_is_validated_before_it_is_stored() {
    let directory = LdapServer::dir(standard_directory::standard());
    let server = TestServer::start("idp-flow-ldap").await;
    let valid = format!(
        "server_addr={} server_insecure=on lookup_bind_dn=\"{SVC_DN}\" lookup_bind_password={SVC_PW} user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\" group_search_base_dn=\"{GROUPS}\" group_search_filter=\"(member=%d)\"",
        directory.addr()
    );
    for (what, config, message) in [
        ("a directory that is not there", "server_addr=127.0.0.1:1 server_insecure=on".to_string(), "Result: LDAP Server Connection Error"),
        ("a lookup that has no user to bind", format!("server_addr={} server_insecure=on user_dn_search_base_dn=\"{PEOPLE}\" user_dn_search_filter=\"(uid=%s)\"", directory.addr()), "Result: LDAP Lookup Bind Error"),
        ("a key that is no key", "server_addr".to_string(), "sub-system 'identity_ldap' cannot have empty keys"),
    ] {
        let (status, text) = answer(&server, "PUT", "/api/v1/identity-providers/ldap/_", &config).await;
        assert_eq!(status, 400, "{what}: {text}");
        assert!(text.starts_with(message), "{what}: {text}");
    }
    let added = server.put("/api/v1/identity-providers/ldap/_", valid).await;
    assert_eq!((added.status, added.json()), (200, json!({"restart": true})), "{}", added.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_that_the_environment_sets_is_not_removed() {
    let idp = Idp::start();
    let config = format!("identity_openid:envcfg client_id=envclient client_secret=secret config_url={} role_policy=readonly", idp.config_url());
    let server = TestServer::start_configured("idp-flow-env", &[config]).await;
    // the environment names a key of the config for the time of the call only: a server that starts meanwhile would wait for the config
    let mut answered = (0, String::new());
    for _ in 0..5 {
        unsafe { std::env::set_var("S3LITE_IDENTITY_OPENID_DISPLAY_NAME_envcfg", "from the environment") };
        answered = answer(&server, "DELETE", "/api/v1/identity-providers/openid/envcfg", "").await;
        unsafe { std::env::remove_var("S3LITE_IDENTITY_OPENID_DISPLAY_NAME_envcfg") };
        if answered.0 == 400 {
            break;
        }
    }
    assert_eq!(answered.0, 400, "{}", answered.1);
    assert!(answered.1.to_lowercase().contains("environment"), "{}", answered.1);
}
