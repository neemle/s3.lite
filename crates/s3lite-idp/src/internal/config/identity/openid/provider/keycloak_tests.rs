use super::KeycloakProvider;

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
