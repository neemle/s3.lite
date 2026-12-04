use super::*;
use crate::internal::config::endpoint::tests::{reply, with_http};
use sha2::{Digest, Sha256};

#[test]
fn a_claim_provider_and_a_role_provider_keep_independent_policy_settings() {
    let mut config = Config::without_providers(reqwest::Client::new(), None);
    let mut claims = ProviderCfg {
        claim_name: "groups".into(),
        claim_prefix: "s3-".into(),
        client_id: "operator-console".into(),
        client_secret: "console-fixture-secret".into(),
        user_readable_claim: "preferred_username".into(),
        claim_userinfo: true,
        ..Default::default()
    };
    let mut role = ProviderCfg {
        client_id: "backup-jobs".into(),
        client_secret: "backup-fixture-secret".into(),
        role_policy: "write-backups".into(),
        user_id_claim: "employee_id".into(),
        ..Default::default()
    };
    config.assign_role(&mut claims, "eu-west-1").unwrap();
    config.assign_role(&mut role, "eu-west-1").unwrap();
    let role_arn = config.add_provider("backup", role).unwrap();
    assert_eq!(config.add_provider("console", claims).unwrap(), *DUMMY_ROLE_ARN);
    assert_eq!(config.get_iam_policy_claim_name(), "s3-groups");
    assert_eq!(config.get_role_info().unwrap()[&role_arn], "write-backups");
    assert_eq!(config.get_user_id_claim("console"), "sub");
    assert_eq!(config.get_user_id_claim("backup"), "employee_id");
    assert_eq!(config.get_user_readable_claim("console"), "preferred_username");
    assert!(config.get_user_id_claim("removed").is_empty());
    assert!(config.get_user_readable_claim("removed").is_empty());
    assert!(config.get_settings().roles.is_none());

    config.enabled = true;
    let duplicated = config.duplicate();
    assert!(Arc::ptr_eq(
        &config.provider_cfgs["console"],
        &duplicated.provider_cfgs["console"]
    ));
    assert!(!duplicated.provider_enabled());
    let settings = duplicated.get_settings();
    let encode = |value: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(value));
    assert!(settings.claim_provider.claim_userinfo_enabled);
    assert_eq!(settings.claim_provider.client_id, "operator-console");
    assert_eq!(
        settings.claim_provider.hashed_client_secret,
        encode("console-fixture-secret")
    );
    let backup = &settings.roles.unwrap()[&role_arn.string()];
    assert_eq!(backup.role_policy, "write-backups");
    assert_eq!(backup.hashed_client_secret, encode("backup-fixture-secret"));
}

#[test]
fn the_settings_never_say_that_openid_is_enabled_as_in_the_original() {
    let mut config = Config::without_providers(reqwest::Client::new(), None);
    let provider = ProviderCfg { client_id: "operator-console".into(), client_secret: "console-fixture-secret".into(), ..Default::default() };
    config.add_provider("console", provider).unwrap();
    let off = config.get_settings();
    assert_eq!(off, admin_types::OpenIDSettings::default(), "a configuration that is off reports nothing");

    config.enabled = true;
    let on = config.get_settings();
    assert!(!on.enabled, "the original never sets Enabled, also when the provider settings are reported");
    assert!(on.region.is_empty(), "the region is not filled here");
    assert_eq!(on.claim_provider.client_id, "operator-console");

    // a configuration that was loaded without any provider is on, and has none to report
    let mut empty = Config::without_providers(reqwest::Client::new(), None);
    empty.enabled = true;
    assert_eq!(empty.get_settings(), admin_types::OpenIDSettings::default());
}

#[test]
fn a_second_claim_provider_cannot_replace_the_first_issuer() {
    let mut config = Config::without_providers(reqwest::Client::new(), None);
    assert!(config.get_iam_policy_claim_name().is_empty());
    assert!(config.get_role_info().is_none());
    assert!(!config.provider_enabled());

    let error = config
        .assign_role(&mut ProviderCfg::default(), "us-east-1")
        .unwrap_err();
    assert!(error.to_string().contains("role policy or claim name"));
    config
        .add_provider(
            "first",
            ProviderCfg {
                claim_name: "groups".into(),
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        config
            .add_provider(
                "second",
                ProviderCfg {
                    claim_name: "roles".into(),
                    ..Default::default()
                }
            )
            .is_err()
    );
    assert_eq!(config.get_iam_policy_claim_name(), "groups");
    assert!(!config.provider_cfgs.contains_key("second"));
}

#[tokio::test]
async fn a_role_without_a_vendor_directory_keeps_the_subject_enabled() {
    let mut config = Config::without_providers(reqwest::Client::new(), None);
    let claims = ProviderCfg { claim_name: "groups".into(), ..Default::default() };
    let role = config.add_provider("employee", claims).unwrap();
    assert!(config.get_role_info().is_none());
    let user = config.lookup_user(&role.string(), "staff-1").await.unwrap();
    assert_eq!(user.id, "staff-1");
    assert!(user.enabled);
    let unknown = config.lookup_user("removed-role", "staff-2").await.unwrap();
    assert_eq!(unknown.id, "staff-2");
    assert!(unknown.enabled);
}

#[tokio::test]
async fn a_configured_vendor_refreshes_its_access_token_only_for_expired_credentials() {
    use crate::internal::config::identity::openid::DiscoveryDoc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut config = Config::without_providers(reqwest::Client::new(), None);
    let mut vendor = ProviderCfg {
        client_id: "archives".into(),
        client_secret: "directory-credential".into(),
        role_policy: "archive-read".into(),
        discovery_doc: DiscoveryDoc { token_endpoint: "https://identity.example/token".into(), ..Default::default() },
        ..Default::default()
    };
    vendor.initialize_provider(&|key| match key {
        "vendor" => "keycloak",
        "keycloak_admin_url" => "https://identity.example/admin",
        "keycloak_realm" => "employees",
        _ => "",
    }.into(), &config.transport).unwrap();
    config.assign_role(&mut vendor, "eu-west-1").unwrap();
    let role = config.add_provider("archives", vendor).unwrap().string();
    let error = with_http(|request| async move {
        assert_eq!(request.url().path(), "/token");
        Err(anyhow::anyhow!("token endpoint unavailable"))
    }, config.lookup_user(&role, "staff-1")).await.unwrap_err();
    assert_eq!(error.to_string(), "token endpoint unavailable");

    let sequence = Arc::new(AtomicUsize::new(0));
    let calls = sequence.clone();
    with_http(move |request| {
        let step = calls.fetch_add(1, Ordering::Relaxed);
        std::future::ready(Ok(match step {
            0 | 4 => {
                assert_eq!(request.url().path(), "/token");
                assert_eq!(*request.method(), reqwest::Method::POST);
                reply(200, r#"{"access_token":"current-token"}"#)
            }
            1 | 2 | 3 | 5 | 6 => {
                assert_eq!(request.url().path(), "/admin/realms/employees/users/staff-1");
                assert_eq!(*request.method(), reqwest::Method::GET);
                assert_eq!(request.headers()["authorization"], "Bearer current-token");
                match step {
                    1 | 2 | 5 => reply(200, r#"{"id":"staff-1","enabled":true}"#),
                    3 => reply(401, ""),
                    _ => reply(503, ""),
                }
            }
            _ => panic!("unexpected token refresh"),
        }))
    }, async {
        for _ in 0..3 {
            let user = config.lookup_user(&role, "staff-1").await.unwrap();
            assert_eq!(user.id, "staff-1");
            assert!(user.enabled);
        }
        let error = config.lookup_user(&role, "staff-1").await.unwrap_err();
        assert!(error.to_string().contains("503 Service Unavailable"));
    }).await;
    assert_eq!(sequence.load(Ordering::Relaxed), 7);
}
