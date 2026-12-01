use super::*;
use crate::internal::config::endpoint::tests::{reply, with_http};
use crate::internal::config::settings_tests::{configured, lock_defaults};
use serde_json::{Map, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const DISCOVERY: &str = r#"{"jwks_uri":"https://issuer.example/keys","token_endpoint":"https://issuer.example/token","userinfo_endpoint":"https://issuer.example/userinfo"}"#;
const URL: &str = "https://issuer.example/.well-known/openid-configuration";

#[tokio::test]
async fn loading_identity_providers_preserves_roles_and_reports_disabled_targets() {
    let _settings = lock_defaults();
    let mut saved = configured(config::IDENTITY_OPEN_ID_SUB_SYS, &[
        (config::DEFAULT, &[]),
        ("jobs", &[
            (config::ENABLE, "on"),
            ("client_id", "backup-jobs"), ("client_secret", "backup-credential"), ("config_url", URL),
            ("role_policy", "write-backups"), ("scopes", "openid,profile"), ("vendor", "keycloak"),
            ("keycloak_admin_url", "https://issuer.example/admin"), ("keycloak_realm", "employees"),
            ("claim_userinfo", "on"), ("jwks_url", "https://old.example/keys"),
        ]),
        ("staff", &[("client_id", "staff-console"), ("config_url", URL), ("claim_name", "groups")]),
        ("disabled", &[("client_id", "retired-client"), ("config_url", URL), (config::ENABLE, "off")]),
    ]);
    let closed = Arc::new(AtomicUsize::new(0));
    let counts = closed.clone();
    let mut config = with_http(|request| async move {
        assert_eq!(request.url().host_str(), Some("issuer.example"));
        assert_eq!(*request.method(), reqwest::Method::GET);
        match request.url().path() {
            "/.well-known/openid-configuration" => Ok(reply(200, DISCOVERY)),
            "/keys" => Ok(reply(200, r#"{"keys":[]}"#)),
            path => panic!("unexpected discovery request {path}"),
        }
    }, lookup_config(&mut saved, None, Some(Arc::new(move || { counts.fetch_add(1, Ordering::Relaxed); })), "eu-west-1")).await.unwrap();

    let available = config.get_config_list(&saved).unwrap();
    let jobs = available.iter().find(|item| item.name == "jobs").unwrap();
    assert!(jobs.enabled);
    assert_eq!(jobs.type_, "openid");
    assert!(config.provider_enabled());
    assert_eq!(config.provider_cfgs["jobs"].get_role_arn(), jobs.role_arn);
    let disabled = available.iter().find(|item| item.name == "disabled").unwrap();
    assert!(!disabled.enabled);
    assert!(disabled.role_arn.is_empty());
    assert_eq!(closed.load(Ordering::Relaxed), 4);
    assert!(enabled(&saved[config::IDENTITY_OPEN_ID_SUB_SYS]["jobs"]));
    assert!(!enabled(&saved[config::IDENTITY_OPEN_ID_SUB_SYS][config::DEFAULT]));
    assert!(saved[config::IDENTITY_OPEN_ID_SUB_SYS]["jobs"].get_value(JWKS_URL).is_empty());

    let info = config.get_config_info(&saved, "jobs").unwrap();
    assert!(info.windows(2).all(|pair| pair[0].key < pair[1].key));
    let role = info.iter().find(|entry| entry.key == "roleARN").unwrap();
    assert_eq!(role.value, jobs.role_arn);
    assert!(!role.is_cfg);
    let enabled = info.iter().find(|entry| entry.key == config::ENABLE).unwrap();
    assert_eq!(enabled.value, "on");
    let error = config.get_config_info(&saved, "missing").unwrap_err();
    assert_eq!(error.to_string(), "provider configuration not found");
    let absent = config.get_config_info(&saved, config::DEFAULT).unwrap();
    assert!(!absent.iter().any(|field| field.key == config::ENABLE || field.key == "roleARN"));
    assert!(available.iter().find(|item| item.name == "staff").unwrap().role_arn.is_empty());
    let enabled_staff = config.get_config_info(&saved, "staff").unwrap();
    assert_eq!(enabled_staff.iter().find(|field| field.key == config::ENABLE).unwrap().value, "on");
    config.enabled = false;
    let staff_info = config.get_config_info(&saved, "staff").unwrap();
    assert_eq!(staff_info.iter().find(|field| field.key == config::ENABLE).unwrap().value, "off");

    let role = arn::parse_text(&jobs.role_arn).unwrap();
    let mut claims = Map::from_iter([("sub".into(), json!("original-subject"))]);
    with_http(|request| async move {
        assert_eq!(request.url().path(), "/userinfo");
        assert_eq!(*request.method(), reqwest::Method::POST);
        assert_eq!(request.headers()["authorization"], "Bearer user-session-token");
        Ok(reply(200, r#"{"sub":"matching-directory-subject","groups":["storage"]}"#))
    }, config.update_userinfo_claims(role, "user-session-token", &mut claims)).await.unwrap();
    assert_eq!(claims["sub"], "original-subject");
    assert_eq!(claims["groups"], json!(["storage"]));
}

#[tokio::test]
async fn lookup_rejects_bad_settings_before_registering_the_provider() {
    let _settings = lock_defaults();
    for (settings, document, expected) in [
        (&[(config::ENABLE, "sometimes")][..], None, "sometimes"),
        (&[("unknown-setting", "present")][..], None, "unknown-setting"),
        (&[("config_url", "no-scheme")][..], None, "unexpected scheme"),
        (&[("client_secret", "configured-secret")][..], None, "unexpected scheme"),
        (&[("config_url", URL), ("scopes", "openid,,profile")][..], Some(DISCOVERY), "empty scope value"),
        (&[("config_url", URL), ("role_policy", "readwrite"), ("claim_name", "groups")][..], Some(DISCOVERY), "cannot both be set"),
        (&[("config_url", URL)][..], Some("{}"), "no JWKS URI found"),
        (&[("config_url", URL)][..], Some(r#"{"jwks_uri":"not-a-url"}"#), "unexpected scheme"),
        (&[("config_url", URL), ("role_policy", "readwrite")][..], Some(DISCOVERY), "client ID must not be empty"),
        (&[("config_url", URL), ("vendor", "keycloak")][..], Some(DISCOVERY), "Admin URL cannot be empty"),
    ] {
        let mut saved = configured(config::IDENTITY_OPEN_ID_SUB_SYS, &[(config::DEFAULT, settings)]);
        let error = with_http(move |request| async move {
            assert_eq!(request.url().path(), "/.well-known/openid-configuration");
            Ok(reply(200, document.expect("invalid configuration must stop before sending HTTP")))
        }, lookup_config(&mut saved, Some(reqwest::Client::new()), None, "eu-west-1")).await.err().unwrap();
        assert!(error.to_string().contains(expected), "{error:#}");
    }
}

#[tokio::test]
async fn no_two_enabled_targets_can_use_the_same_openid_client_id() {
    let _settings = lock_defaults();
    let settings = [("client_id", "backup-jobs"), ("config_url", URL), ("role_policy", "backup")];
    let mut saved = configured(config::IDENTITY_OPEN_ID_SUB_SYS, &[("first", &settings), ("other", &settings)]);
    let error = with_http(|request| async move {
        match request.url().path() {
            "/.well-known/openid-configuration" => Ok(reply(200, DISCOVERY)),
            "/keys" => Ok(reply(200, r#"{"keys":[]}"#)),
            path => panic!("unexpected discovery request {path}"),
        }
    }, lookup_config(&mut saved, None, None, "eu-west-1")).await.err().unwrap();

    assert_eq!(error.to_string(), "Client ID backup-jobs is present with multiple OpenID configurations");
}

#[tokio::test]
async fn a_discovery_status_error_calls_the_close_hook_and_keeps_the_endpoint_context() {
    let _settings = lock_defaults();
    let mut saved = configured(config::IDENTITY_OPEN_ID_SUB_SYS, &[(config::DEFAULT, &[("config_url", URL)])]);
    let closed = Arc::new(AtomicUsize::new(0));
    let counts = closed.clone();
    let error = with_http(|_| async { Ok(reply(503, "unavailable")) }, lookup_config(
        &mut saved, None, Some(Arc::new(move || { counts.fetch_add(1, Ordering::Relaxed); })), "eu-west-1",
    )).await.err().unwrap();

    assert!(error.to_string().contains(URL));
    assert!(error.to_string().contains("503 Service Unavailable"));
    assert_eq!(closed.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn registration_refuses_an_extra_claim_provider_or_an_unavailable_jwks() {
    let _settings = lock_defaults();
    let mut two = configured(config::IDENTITY_OPEN_ID_SUB_SYS, &[
        ("employees", &[("client_id", "employees"), ("config_url", URL)]),
        ("partners", &[("client_id", "partners"), ("config_url", URL)]),
    ]);
    let error = with_http(|request| async move {
        match request.url().path() {
            "/.well-known/openid-configuration" => Ok(reply(200, DISCOVERY)),
            "/keys" => Ok(reply(200, r#"{"keys":[]}"#)),
            path => panic!("unexpected provider request {path}"),
        }
    }, lookup_config(&mut two, None, None, "eu-west-1")).await.err().unwrap();
    assert!(error.to_string().contains("Only one OpenID provider"));

    let mut one = configured(config::IDENTITY_OPEN_ID_SUB_SYS, &[(config::DEFAULT, &[("config_url", URL), ("client_id", "employees")])]);
    let error = with_http(|request| async move {
        match request.url().path() {
            "/.well-known/openid-configuration" => Ok(reply(200, DISCOVERY)),
            "/keys" => Ok(reply(503, "")),
            path => panic!("unexpected provider request {path}"),
        }
    }, lookup_config(&mut one, None, None, "eu-west-1")).await.err().unwrap();
    assert_eq!(error.to_string(), "503 Service Unavailable");
}
