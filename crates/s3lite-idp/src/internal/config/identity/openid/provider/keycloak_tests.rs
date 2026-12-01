use super::KeycloakProvider;
use crate::internal::config::endpoint::tests::{reply, with_http};
use crate::internal::config::identity::openid::provider::is_err_access_token_expired;

fn provider(realm: &str) -> KeycloakProvider {
    KeycloakProvider::new(
        "https://identity.example/admin/",
        realm,
        "https://identity.example/token",
        reqwest::Client::new(),
    )
    .unwrap()
}

#[test]
fn keycloak_encodes_each_user_id_as_one_segment_in_the_configured_realm() {
    let provider = provider("employees");
    for (user_id, encoded) in [
        ("alice-42", "alice-42"),
        ("accounts/alice", "accounts%2Falice"),
        ("accounts/./alice", "accounts%2F.%2Falice"),
        ("accounts/../alice", "accounts%2F..%2Falice"),
        ("accounts\\alice", "accounts%5Calice"),
        ("accounts%2Falice", "accounts%252Falice"),
        ("alice?profile#work", "alice%3Fprofile%23work"),
    ] {
        assert_eq!(
            provider.user_url(user_id).unwrap().as_str(),
            format!("https://identity.example/admin/realms/employees/users/{encoded}"),
            "user id {user_id:?}"
        );
    }
}

#[tokio::test]
async fn keycloak_rejects_empty_dot_and_control_segments_before_authentication() {
    let provider = provider("");
    assert_eq!(
        provider.user_url("alice-42").unwrap().as_str(),
        "https://identity.example/admin/realms/master/users/alice-42"
    );
    for user_id in ["", ".", "..", "alice\t42", "alice\r42", "alice\n42"] {
        let error = provider.lookup_user(user_id).await.unwrap_err();
        assert_eq!(error.to_string(), "Invalid Keycloak user ID");
    }
}

#[test]
fn keycloak_rejects_a_configured_realm_that_url_parsing_would_rewrite() {
    for realm in [".", "..", "employee\trealm"] {
        let error = KeycloakProvider::new(
            "https://identity.example/admin/",
            realm,
            "https://identity.example/token",
            reqwest::Client::new(),
        )
        .err()
        .expect("realm should be rejected");
        assert_eq!(error.to_string(), "Invalid Keycloak realm");
    }
}

#[test]
fn keycloak_configuration_needs_a_hierarchical_admin_url_and_token_endpoint() {
    for (admin, token, error) in [
        ("", "https://identity.example/token", "Admin URL cannot be empty"),
        ("mailto:admin@example.org", "https://identity.example/token", "not a hierarchical URL"),
        ("identity", "https://identity.example/token", "Unable to parse the adminURL"),
        ("https://identity.example/admin", "", "missing OpenID token endpoint"),
    ] {
        let result = KeycloakProvider::new(admin, "employees", token, reqwest::Client::new());
        assert!(result.err().unwrap().to_string().contains(error));
    }
}

#[tokio::test]
async fn a_service_token_authorizes_user_lookup_and_directory_statuses_remain_distinct() {
    let provider = provider("employees");
    assert!(is_err_access_token_expired(&provider.lookup_user("alice").await.unwrap_err()));
    for (status, document) in [
        (200, r#"{"id":"alice","username":"Alice","enabled":true}"#),
        (206, r#"{"id":"alice","username":"Alice","enabled":true}"#),
        (401, ""),
        (404, ""),
        (503, ""),
    ] {
        let found = with_http(
            move |request| async move {
                match request.method().as_str() {
                    "POST" => {
                        assert_eq!(request.url().path(), "/token");
                        assert_eq!(request.headers()["content-type"], "application/x-www-form-urlencoded");
                        let body = request.body().unwrap().as_bytes().unwrap();
                        let form: std::collections::HashMap<_, _> = url::form_urlencoded::parse(body).collect();
                        assert_eq!(form["client_id"], "backup-service");
                        assert_eq!(form["client_secret"], "login+password");
                        assert_eq!(form["grant_type"], "client_credentials");
                        Ok(reply(200, r#"{"access_token":"service-token"}"#))
                    }
                    "GET" => {
                        assert_eq!(request.url().path(), "/admin/realms/employees/users/alice");
                        assert_eq!(request.headers()["authorization"], "Bearer service-token");
                        Ok(reply(status, document))
                    }
                    method => panic!("unexpected HTTP method {method}"),
                }
            },
            async {
                provider.login_with_client_id("backup-service", "login+password").await.unwrap();
                provider.lookup_user("alice").await
            },
        ).await;

        match status {
            200 | 206 => {
                let user = found.unwrap();
                assert_eq!((user.id.as_str(), user.name.as_str(), user.enabled), ("alice", "Alice", true));
            }
            401 => assert!(is_err_access_token_expired(&found.unwrap_err())),
            404 => {
                let user = found.unwrap();
                assert_eq!(user.id, "alice");
                assert!(!user.enabled);
            }
            _ => assert_eq!(found.unwrap_err().to_string(), "Unable to lookup - keycloak user lookup returned 503 Service Unavailable"),
        }
    }
}

#[tokio::test]
async fn an_invalid_token_endpoint_is_reported_by_the_configured_http_client() {
    let provider = KeycloakProvider::new(
        "https://identity.example/admin",
        "employees",
        "relative-token-url",
        reqwest::Client::new(),
    ).unwrap();

    let error = provider.login_with_client_id("backup-service", "login-password").await.unwrap_err();

    assert!(error.downcast_ref::<reqwest::Error>().unwrap().is_builder());
}

#[tokio::test]
async fn keycloak_reports_token_decoding_and_directory_transport_errors() {
    let provider = provider("employees");
    let unreadable = with_http(|_| async { Ok(reply(200, "{")) },
        provider.login_with_client_id("backup-service", "password"),
    ).await.unwrap_err();
    assert!(unreadable.downcast_ref::<reqwest::Error>().unwrap().is_decode());

    with_http(|_| async { Ok(reply(200, r#"{"access_token":"service-token"}"#)) },
        provider.login_with_client_id("backup-service", "password"),
    ).await.unwrap();
    let unavailable = with_http(|_| async { Err(anyhow::anyhow!("user directory unavailable")) },
        provider.lookup_user("alice"),
    ).await.unwrap_err();
    assert_eq!(unavailable.to_string(), "user directory unavailable");
    let malformed = with_http(|_| async { Ok(reply(200, "{")) }, provider.lookup_user("alice")).await.unwrap_err();
    assert!(malformed.downcast_ref::<reqwest::Error>().unwrap().is_decode());
}
