use super::KeycloakProvider;
use crate::internal::config::identity::openid::provider::is_err_access_token_expired;

#[test]
fn constructor_requires_a_hierarchical_admin_url_and_token_endpoint() {
    for (admin, token, expected) in [
        ("", "https://issuer.example/token", "Admin URL cannot be empty"),
        (
            "issuer.example",
            "https://issuer.example/token",
            "Unable to parse the adminURL",
        ),
        (
            "mailto:oidc@example.test",
            "https://issuer.example/token",
            "not a hierarchical URL",
        ),
        ("https://issuer.example/admin", "", "missing OpenID token endpoint"),
    ] {
        let error = KeycloakProvider::new(admin, "staff", token, reqwest::Client::default())
            .err()
            .unwrap();
        assert!(error.to_string().contains(expected), "{error:#}");
    }
}

#[tokio::test]
async fn an_uninitialized_provider_reports_that_it_needs_a_token_before_lookup() {
    let provider = KeycloakProvider::new(
        "https://issuer.example/admin",
        "",
        "https://issuer.example/token",
        reqwest::Client::default(),
    )
    .unwrap();
    assert_eq!(
        provider.user_url("worker-14").path(),
        "/admin/realms/master/users/worker-14"
    );
    let error = provider.lookup_user("worker-14").await.err().unwrap();
    assert!(is_err_access_token_expired(&error));
}
