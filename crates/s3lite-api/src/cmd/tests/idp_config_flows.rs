//! The configs of the identity providers that the admin API adds, updates and removes against a provider that answers: what is
//! stored and reported back, which requests are refused for the state of the config, and that a config set by the environment is
//! not removed. The change is stored for the next start: what the server runs on is the config it started with.
use super::identity_world::{lose_two_drives, plant_unreadable_config};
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
    let (status, text) = answer(&server, "POST", "/api/v1/identity-providers/openid/_", &openid_config(&idp, "default-client")).await;
    assert_eq!((status, text.as_str()), (400, "No such IDP configuration exists"), "an update of a default config that the server does not run on");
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
    // the environment names a key of the config for the time of the call only: a server that starts meanwhile would wait for the
    // config, and the validation of a config of another test turns the environment off while it runs
    let _validations_wait = s3lite_kernel::pkg::env::lock_set_env();
    s3lite_kernel::pkg::env::set_env_on();
    let mut answered = (0, String::new());
    let mut info = String::new();
    for _ in 0..5 {
        s3lite_kernel::pkg::envname::override_var("S3LITE_IDENTITY_OPENID_DISPLAY_NAME_envcfg", Some("from the environment"));
        info = server.get("/api/v1/identity-providers/openid/envcfg").await.text();
        answered = answer(&server, "DELETE", "/api/v1/identity-providers/openid/envcfg", "").await;
        s3lite_kernel::pkg::envname::override_var("S3LITE_IDENTITY_OPENID_DISPLAY_NAME_envcfg", None);
        if answered.0 == 400 {
            break;
        }
    }
    assert_eq!(answered.0, 400, "{} {info}", answered.1);
    assert!(answered.1.to_lowercase().contains("environment"), "{}", answered.1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_that_is_too_large_is_refused() {
    let server = TestServer::start("idp-flow-large").await;
    let reply = server.put("/api/v1/identity-providers/openid/dex2", "a".repeat(262_273)).await;
    assert_eq!(reply.status, 400, "{}", reply.text());
    assert!(message(&reply).contains("exceeds the allowed maximum"), "{}", reply.text());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_cannot_store_the_config_does_not_claim_a_change() {
    let idp = Idp::start();
    // the history of the changes cannot be written
    let server = TestServer::start("idp-flow-history").await;
    for drive in server.app.infra.drives.snapshot().into_iter().flatten() {
        let config = std::path::Path::new(&drive.endpoint().path).join(".s3lite.sys/config");
        std::fs::create_dir_all(&config).unwrap();
        std::fs::write(config.join("history"), b"not a directory").unwrap();
    }
    let reply = server.put("/api/v1/identity-providers/openid/dex2", openid_config(&idp, "dex2-client")).await;
    assert!(reply.status >= 400, "{} {}", reply.status, reply.text());

    // the stored config cannot be read
    let server = started_with_openid("idp-flow-unreadable", &idp).await;
    plant_unreadable_config(&server, "config.json");
    for (method, path) in [("PUT", "/api/v1/identity-providers/openid/dex2"), ("DELETE", "/api/v1/identity-providers/openid/dex1")] {
        let reply = server.send(server.call(method, path).body(openid_config(&idp, "dex2-client"))).await;
        assert_eq!(reply.status, 500, "{method} {path}: {}", reply.text());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_that_is_stored_is_validated_again_with_the_others_when_one_is_removed() {
    let idp = Idp::start();
    let server = started_with_openid("idp-flow-revalidate", &idp).await;
    for name in ["dex1", "_"] {
        let updated = server.post(&format!("/api/v1/identity-providers/openid/{name}"), openid_config(&idp, &format!("{name}-client"))).await;
        assert_eq!(updated.status, 200, "{name}: {}", updated.text());
    }
    drop(idp);
    let (status, text) = answer(&server, "DELETE", "/api/v1/identity-providers/openid/dex1", "").await;
    assert_eq!(status, 400, "the provider of the config that stays does not answer: {text}");
    // a config that the server runs on but the stored config does not have is not there to remove
    let server = started_with_openid("idp-flow-not-stored", &Idp::start()).await;
    let (status, text) = answer(&server, "DELETE", "/api/v1/identity-providers/openid/dex1", "").await;
    assert_eq!((status, text.contains("does not exist")), (404, true), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_that_cannot_write_does_not_claim_the_change_of_a_config() {
    let idp = Idp::start();
    let server = started_with_openid("idp-flow-readonly", &idp).await;
    for (method, path, client_id) in [("PUT", "/api/v1/identity-providers/openid/dex2", "dex2-client"), ("POST", "/api/v1/identity-providers/openid/dex1", "dex1-client")] {
        assert_eq!(server.send(server.call(method, path).body(openid_config(&idp, client_id))).await.status, 200, "{method} {path}");
    }
    lose_two_drives(&server);
    for (method, path) in [("PUT", "/api/v1/identity-providers/openid/dex3"), ("POST", "/api/v1/identity-providers/openid/dex1"), ("DELETE", "/api/v1/identity-providers/openid/dex1")] {
        let reply = server.send(server.call(method, path).body(openid_config(&idp, "dex3-client"))).await;
        assert!(reply.status >= 500, "{method} {path}: {} {}", reply.status, reply.text());
    }
}
