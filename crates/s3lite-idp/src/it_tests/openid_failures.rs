//! OpenID discovery and key retrieval when the provider misbehaves, and the role ARN rules that depend on the shape
//! of the provider's URLs.
use crate::it_tests::async_http::{AsyncServer, Behaviour};
use crate::it_tests::common::{cfg, clean, client, env_with, without_defaults};
use crate::it_tests::http::truncated_body_base;
use crate::it_tests::idp::Idp;
use s3lite_config::internal::config;
use crate::internal::config::identity::openid::{self, CloseRespFn};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

async fn lookup_with_hook(lines: &[&str]) -> (anyhow::Result<openid::Config>, usize) {
    let closed = Arc::new(AtomicUsize::new(0));
    let counted = closed.clone();
    let hook: CloseRespFn = Arc::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    let mut test_cfg = cfg(lines);
    let result = openid::lookup_config(&mut test_cfg, Some(client()), Some(hook), "").await;
    (result, closed.load(Ordering::SeqCst))
}

fn claim_line(config_url: &str) -> String {
    format!("identity_openid config_url={config_url} client_id=cid client_secret=sec")
}

async fn closed_port_base() -> String {
    let server = AsyncServer::start(Behaviour::Ok).await;
    let base = server.base();
    server.stop().await;
    base
}

#[tokio::test]
async fn a_failing_discovery_still_closes_the_response() {
    let _e = clean();
    let idp = Idp::start();
    idp.state.lock().unwrap().discovery_status = 503;
    let (result, closed) = lookup_with_hook(&[&claim_line(&idp.config_url())]).await;
    assert!(result.is_err());
    assert_eq!(closed, 1);
}

#[tokio::test]
async fn a_discovery_document_that_is_not_json_fails_the_lookup() {
    let _e = clean();
    let idp = Idp::start();
    idp.state.lock().unwrap().discovery_body = Some("this is not a document".into());
    let (result, closed) = lookup_with_hook(&[&claim_line(&idp.config_url())]).await;
    assert!(result.is_err());
    assert_eq!(closed, 1, "the body was read");
}

#[tokio::test]
async fn a_discovery_response_cut_off_in_the_body_fails_the_lookup() {
    let _e = clean();
    let line = claim_line(&format!("{}/.well-known/openid-configuration", truncated_body_base()));
    assert!(lookup_with_hook(&[&line]).await.0.is_err());
}

#[tokio::test]
async fn an_unreachable_provider_fails_the_lookup() {
    let _e = clean();
    let line = claim_line(&format!("{}/.well-known/openid-configuration", closed_port_base().await));
    assert!(lookup_with_hook(&[&line]).await.0.is_err());
    // a port the HTTP client refuses although the URL parses
    assert!(lookup_with_hook(&[&claim_line("http://127.0.0.1:99999/.well-known/openid-configuration")]).await.0.is_err());
}

#[tokio::test]
async fn a_jwks_that_cannot_be_read_fails_the_lookup() {
    let _e = clean();
    let idp = Idp::start();
    let line = claim_line(&idp.config_url());
    // not JSON
    idp.state.lock().unwrap().jwks_body = Some("no keys here".into());
    let (result, closed) = lookup_with_hook(&[&line]).await;
    assert!(result.is_err());
    assert_eq!(closed, 2, "discovery and key set were both read");
    idp.state.lock().unwrap().jwks_body = None;
    // cut off in the body
    idp.state.lock().unwrap().jwks_base = Some(truncated_body_base());
    assert!(lookup_with_hook(&[&line]).await.0.is_err());
    // nobody there
    idp.state.lock().unwrap().jwks_base = Some(closed_port_base().await);
    assert!(lookup_with_hook(&[&line]).await.0.is_err());
    // not an http(s) URL
    idp.state.lock().unwrap().jwks_base = Some("ftp://keys.example.org".into());
    assert!(lookup_with_hook(&[&line]).await.0.is_err());
}

/// A configuration of the default target that the admin API would refuse to store: `key` is set directly.
fn with_raw(mut server_config: config::Config, key: &str, value: &str) -> config::Config {
    server_config.get_mut(config::IDENTITY_OPEN_ID_SUB_SYS).unwrap().get_mut("_").unwrap().set(key, value);
    server_config
}

async fn lookup_config_with(mut server_config: config::Config) -> anyhow::Result<openid::Config> {
    openid::lookup_config(&mut server_config, Some(client()), None, "").await
}

#[tokio::test]
async fn a_role_provider_needs_a_client_id() {
    let _e = clean();
    let idp = Idp::start();
    // only the URL and the role policy are set: the entry is a provider (not by an explicit enable flag, but by its URL)
    let server_config = with_raw(with_raw(cfg(&[]), "config_url", &idp.config_url()), "role_policy", "rw");
    let error = lookup_config_with(server_config).await.err().unwrap().to_string();
    assert_eq!(error, "client ID must not be empty");
}

#[tokio::test]
async fn the_enable_entry_of_a_provider_follows_the_live_configuration() {
    let idp = Idp::start();
    // a provider that only the environment configures has no stored enable entry
    let _e = env_with(&[
        ("S3LITE_IDENTITY_OPENID_CONFIG_URL", &idp.config_url()),
        ("S3LITE_IDENTITY_OPENID_CLIENT_ID", "cid"),
        ("S3LITE_IDENTITY_OPENID_CLIENT_SECRET", "sec"),
    ]);
    let server_config = cfg(&[]);
    let mut value = lookup_config_with(cfg(&[])).await.unwrap();
    let enabled = |value: &openid::Config| value.get_config_info(&server_config, "_").unwrap().into_iter().find(|info| info.key == "enable").unwrap().value;
    assert_eq!(enabled(&value), "on");
    value.enabled = false;
    assert_eq!(enabled(&value), "off");
    // a stored value is reported as it is, even when no provider runs under the name
    let other = cfg(&["identity_openid:ghost config_url=http://127.0.0.1:1/x client_id=x enable=off"]);
    assert_eq!(value.get_config_info(&other, "ghost").unwrap().iter().find(|info| info.key == "enable").unwrap().value, "off");
}

#[tokio::test]
async fn a_provider_is_enabled_by_any_of_its_main_settings_or_by_enable_on() {
    let _e = clean();
    let idp = Idp::start();
    // a secret alone makes the entry a provider, one that cannot work without a discovery URL
    let secret_only = with_raw(with_raw(cfg(&[]), "client_secret", "s"), "config_url", "");
    assert!(lookup_config_with(secret_only).await.is_err());
    // enable=on does the same without any other setting
    assert!(lookup_config_with(with_raw(cfg(&[]), "enable", "on")).await.is_err());
    // and an explicit enable=on with the settings works
    let line = format!("{} enable=on", claim_line(&idp.config_url()));
    assert_eq!(lookup_with_hook(&[&line]).await.0.unwrap().provider_cfgs.len(), 1);
}

#[tokio::test]
async fn keys_that_the_sub_system_does_not_know_fail_the_lookup() {
    let _e = clean();
    let idp = Idp::start();
    let mut server_config = cfg(&[&claim_line(&idp.config_url())]);
    server_config.get_mut(config::IDENTITY_OPEN_ID_SUB_SYS).unwrap().get_mut("_").unwrap().set("bogus_key", "1");
    let error = openid::lookup_config(&mut server_config, Some(client()), None, "").await.err().unwrap().to_string();
    assert!(error.contains("bogus_key"), "{error}");
}

#[test]
fn listing_and_describing_configurations_fail_without_registered_defaults() {
    let held = clean();
    let provider = openid::Config::default();
    let server_config = cfg(&[]);
    without_defaults(&held, config::IDENTITY_OPEN_ID_SUB_SYS, || {
        assert!(provider.get_config_list(&server_config).is_err());
        assert!(provider.get_config_info(&server_config, "_").is_err());
    });
    // the registry is whole again
    assert_eq!(provider.get_config_list(&server_config).unwrap().len(), 1);
}
