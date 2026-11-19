//! OpenID Connect: discovery, JWKS retrieval, role ARNs, provider listing, settings and claim helpers, against an
//! in-process provider (`idp.rs`).
use crate::common::{cfg, clean, client, env_with};
use crate::idp::{b64, jwk_of, Idp, KID};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::openid::{self, CryptoPublicKey, DUMMY_ROLE_ARN};
use s3lite_kernel::domain::kernel::arn;
use sha1::Digest;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

async fn lookup(lines: &[&str], region: &str) -> anyhow::Result<openid::Config> {
    let mut test_cfg = cfg(lines);
    openid::lookup_config(&mut test_cfg, Some(client()), None, region).await
}

async fn lookup_err(lines: &[&str]) -> String {
    lookup(lines, "").await.err().unwrap_or_else(|| panic!("{lines:?} must fail")).to_string()
}

fn claim_cfg(idp: &Idp) -> String {
    format!("identity_openid config_url={} client_id=cid client_secret=sec", idp.config_url())
}

fn role_arn_of(client_id: &str, region: &str) -> arn::ARN {
    let id = b64(&sha1::Sha1::digest(client_id.as_bytes()));
    arn::new_iam_role_arn(&id, region).unwrap()
}

#[tokio::test]
async fn discovery_and_jwks_are_fetched_once_and_the_key_is_decoded() {
    let _e = clean();
    let idp = Idp::start();
    let found = lookup(&[&claim_cfg(&idp)], "us-east-1").await.unwrap();
    assert!(found.enabled);
    assert_eq!(found.provider_cfgs.len(), 1);
    let provider_cfg = &found.provider_cfgs["_"];
    assert_eq!(provider_cfg.discovery_doc.jwks_uri, format!("{}/keys", idp.srv.base()));
    assert_eq!(provider_cfg.discovery_doc.user_info_endpoint, format!("{}/userinfo", idp.srv.base()));
    assert_eq!(provider_cfg.jwks_url.string(), format!("{}/keys", idp.srv.base()));
    assert_eq!(idp.srv.requests_to("/.well-known/openid-configuration").len(), 1);
    assert_eq!(idp.srv.requests_to("/keys").len(), 1);
    match found.pub_keys.get(KID).expect("key k1 loaded") {
        CryptoPublicKey::Ecdsa { curve, .. } => assert_eq!(curve, "P-256"),
        other => panic!("unexpected key {other:?}"),
    }
    // a claim-based provider is registered under the dummy ARN, has no vendor provider and no role info
    assert!(found.arn_provider_cfgs_map.contains_key(&*DUMMY_ROLE_ARN));
    assert!(found.get_role_info().is_none());
    assert!(!found.provider_enabled());
    assert_eq!(found.get_iam_policy_claim_name(), "policy");
}

#[tokio::test]
async fn nothing_configured_is_enabled_with_no_providers() {
    let _e = clean();
    let found = lookup(&[], "").await.unwrap();
    assert!(found.enabled);
    assert!(found.provider_cfgs.is_empty());
    assert_eq!(found.get_iam_policy_claim_name(), "");
    assert_eq!(found.get_user_id_claim("_"), "");
}

#[tokio::test]
async fn config_from_the_environment_overrides_the_stored_values() {
    let idp = Idp::start();
    let url = idp.config_url();
    let _e = env_with(&[
        ("S3LITE_IDENTITY_OPENID_CONFIG_URL", &url),
        ("S3LITE_IDENTITY_OPENID_CLIENT_ID", "env-client"),
        ("S3LITE_IDENTITY_OPENID_CLAIM_NAME", "groups"),
        ("S3LITE_IDENTITY_OPENID_CLAIM_PREFIX", "idp:"),
        ("S3LITE_IDENTITY_OPENID_USER_ID_CLAIM", "email"),
    ]);
    let found = lookup(&["identity_openid client_id=stored client_secret=s config_url=http://127.0.0.1:1/never"], "").await.unwrap();
    assert_eq!(found.provider_cfgs["_"].client_id, "env-client");
    assert_eq!(found.get_iam_policy_claim_name(), "idp:groups");
    assert_eq!(found.get_user_id_claim("_"), "email");
    assert_eq!(found.get_user_readable_claim("_"), "");
}

#[tokio::test]
async fn role_policy_derives_a_stable_arn_from_the_client_id() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("identity_openid:corp config_url={} client_id=my-client client_secret=s3cr3t role_policy=readwrite", idp.config_url());
    let found = lookup(&[&line], "eu-west-1").await.unwrap();
    let want = role_arn_of("my-client", "eu-west-1");
    assert_eq!(found.provider_cfgs["corp"].get_role_arn(), want.string());
    assert_eq!(found.arn_provider_cfgs_map.len(), 1);
    assert!(found.arn_provider_cfgs_map.contains_key(&want));
    let roles = found.get_role_info().expect("role based provider");
    assert_eq!(roles.get(&want).map(String::as_str), Some("readwrite"));
    // no claim based provider
    assert_eq!(found.get_iam_policy_claim_name(), "");
    // the same client id gives the same ARN on a second start
    let again = lookup(&[&line], "eu-west-1").await.unwrap();
    assert_eq!(again.provider_cfgs["corp"].get_role_arn(), want.string());

    let list = found.get_config_list(&cfg(&[&line])).unwrap();
    // the always present default target is listed too, as disabled
    let by_name: HashMap<&str, _> = list.iter().map(|i| (i.name.as_str(), i)).collect();
    assert_eq!(list.len(), 2);
    assert_eq!((by_name["corp"].type_.as_str(), by_name["corp"].enabled), ("openid", true));
    assert_eq!(by_name["corp"].role_arn, want.string());
    assert!(!by_name["_"].enabled && by_name["_"].role_arn.is_empty());
}

#[tokio::test]
async fn settings_expose_hashed_secrets_per_role_and_for_the_claim_provider() {
    use sha2::Digest as _;
    let _e = clean();
    let idp = Idp::start();
    let url = idp.config_url();
    let role = format!("identity_openid:r config_url={url} client_id=c-role client_secret=role-secret role_policy=p1");
    let claim = format!("identity_openid:c config_url={url} client_id=c-claim client_secret=claim-secret claim_userinfo=off");
    let found = lookup(&[&role, &claim], "us-east-1").await.unwrap();
    let state = found.get_settings();
    let hashed = |text: &str| b64(&sha2::Sha256::digest(text.as_bytes()));
    assert_eq!(state.claim_provider.client_id, "c-claim");
    assert_eq!(state.claim_provider.hashed_client_secret, hashed("claim-secret"));
    let roles = state.roles.expect("roles");
    let test_role = &roles[&role_arn_of("c-role", "us-east-1").string()];
    assert_eq!((test_role.role_policy.as_str(), test_role.client_id.as_str()), ("p1", "c-role"));
    assert_eq!(test_role.hashed_client_secret, hashed("role-secret"));
    assert!(!test_role.claim_userinfo_enabled);
    // a disabled configuration reports nothing
    let mut off = found.duplicate();
    off.enabled = false;
    assert!(off.get_settings().roles.is_none());
}

#[tokio::test]
async fn scopes_are_a_comma_separated_list_without_empty_entries() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("{} scopes=\"openid, email\"", claim_cfg(&idp));
    lookup(&[&line], "").await.unwrap();
    let bad = format!("{} scopes=\"openid,,email\"", claim_cfg(&idp));
    assert!(lookup_err(&[&bad]).await.contains("empty scope value is not allowed"));
}

#[tokio::test]
async fn invalid_provider_configurations_are_rejected() {
    let _e = clean();
    let idp = Idp::start();
    let url = idp.config_url();
    let cases: Vec<(String, &str)> = vec![
        (format!("identity_openid config_url={url} client_id=a client_secret=s role_policy=p claim_name=groups"), "cannot both be set"),
        (format!("identity_openid config_url={url} client_id=a client_secret=s claim_name=\"\""), "A role policy or claim name must be specified"),
    ];
    for (line, want) in &cases {
        let text = lookup_err(&[line]).await;
        assert!(text.contains(want), "{line}: {text}");
    }
    assert!(!lookup_err(&["identity_openid client_id=a client_secret=s config_url=not-a-url"]).await.is_empty());
}

#[tokio::test]
async fn duplicate_client_ids_and_two_claim_providers_are_rejected() {
    let _e = clean();
    let idp = Idp::start();
    let url = idp.config_url();
    let dup = [format!("identity_openid:a config_url={url} client_id=same client_secret=s role_policy=p"), format!("identity_openid:b config_url={url} client_id=same client_secret=s role_policy=q")];
    let text = lookup_err(&[&dup[0], &dup[1]]).await;
    assert!(text.contains("Client ID same is present with multiple OpenID configurations"), "{text}");

    let two = [format!("identity_openid:a config_url={url} client_id=one client_secret=s"), format!("identity_openid:b config_url={url} client_id=two client_secret=s")];
    let text = lookup_err(&[&two[0], &two[1]]).await;
    assert_eq!(text, "Only one OpenID provider can be configured if not using role policy mapping");
    // role based providers can be combined
    let ok = [format!("identity_openid:a config_url={url} client_id=one client_secret=s role_policy=p"), format!("identity_openid:b config_url={url} client_id=two client_secret=s role_policy=q")];
    let found = lookup(&[&ok[0], &ok[1]], "").await.unwrap();
    assert_eq!(found.arn_provider_cfgs_map.len(), 2);
    assert_eq!(found.get_role_info().unwrap().len(), 2);
}

#[tokio::test]
async fn explicit_enable_off_skips_a_provider_and_deprecated_keys_are_dropped() {
    let _e = clean();
    let idp = Idp::start();
    let off = "identity_openid:x config_url=http://127.0.0.1:1/dead client_id=dead client_secret=s enable=off";
    let mut test_cfg = cfg(&[off, &claim_cfg(&idp)]);
    // jwks_url is a removed key: LookupConfig strips it instead of failing the key validation
    test_cfg.get_mut(config::IDENTITY_OPEN_ID_SUB_SYS).unwrap().get_mut("_").unwrap().set("jwks_url", "http://127.0.0.1:1/ignored");
    let test_config = openid::lookup_config(&mut test_cfg, Some(client()), None, "").await.unwrap();
    assert_eq!(test_config.provider_cfgs.len(), 1);
    assert!(test_config.provider_cfgs.contains_key("_") && !test_config.provider_cfgs.contains_key("x"));
    // enable=maybe is not a boolean
    assert!(!lookup_err(&["identity_openid enable=maybe"]).await.is_empty());
}

#[tokio::test]
async fn a_discovery_failure_fails_the_lookup() {
    let _e = clean();
    let idp = Idp::start();
    idp.state.lock().unwrap().discovery_status = 503;
    let text = lookup_err(&[&claim_cfg(&idp)]).await;
    assert!(text.contains("unexpected error returned by") && text.contains("503"), "{text}");

    idp.state.lock().unwrap().discovery_status = 200;
    idp.state.lock().unwrap().jwks_uri = false;
    let text = lookup_err(&[&claim_cfg(&idp)]).await;
    assert!(text.contains("no JWKS URI found in your provider's discovery doc"), "{text}");

    idp.state.lock().unwrap().jwks_uri = true;
    idp.state.lock().unwrap().jwks_status = 500;
    let text = lookup_err(&[&claim_cfg(&idp)]).await;
    assert!(text.contains("500"), "{text}");
}

#[tokio::test]
async fn the_close_hook_runs_after_every_response_body() {
    let _e = clean();
    let idp = Idp::start();
    let n = Arc::new(AtomicUsize::new(0));
    let n2 = n.clone();
    let hook: openid::CloseRespFn = Arc::new(move || {
        n2.fetch_add(1, Ordering::SeqCst);
    });
    let mut test_cfg = cfg(&[&claim_cfg(&idp)]);
    openid::lookup_config(&mut test_cfg, Some(client()), Some(hook), "").await.unwrap();
    assert_eq!(n.load(Ordering::SeqCst), 2, "discovery + JWKS");
}

#[tokio::test]
async fn config_info_reports_stored_and_env_values_sorted_by_key() {
    let idp = Idp::start();
    let url = idp.config_url();
    let _e = env_with(&[("S3LITE_IDENTITY_OPENID_DISPLAY_NAME_corp", "Corp SSO")]);
    let line = format!("identity_openid:corp config_url={url} client_id=cid client_secret=s role_policy=rw");
    let test_cfg = cfg(&[&line]);
    let found = lookup(&[&line], "us-east-1").await.unwrap();
    let info = found.get_config_info(&test_cfg, "corp").unwrap();
    let keys: Vec<&str> = info.iter().map(|i| i.key.as_str()).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    let by = |k: &str| info.iter().find(|i| i.key == k).unwrap_or_else(|| panic!("missing {k}"));
    assert_eq!(by("client_id").value, "cid");
    assert!(by("client_id").is_cfg && !by("client_id").is_env);
    assert!(by("display_name").is_env && by("display_name").value == "Corp SSO");
    assert_eq!(by("roleARN").value, role_arn_of("cid", "us-east-1").string());
    assert!(!by("roleARN").is_cfg);
    // the enable flag comes from the live configuration
    assert_eq!(by("enable").value, "on");
    assert_eq!(found.get_config_info(&test_cfg, "nope").err().unwrap().to_string(), "provider configuration not found");
}

#[tokio::test]
async fn jwks_documents_with_several_keys_load_every_key() {
    let _e = clean();
    let idp = Idp::start();
    let other = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
    idp.state.lock().unwrap().keys.push(jwk_of(&other, "k2"));
    let found = lookup(&[&claim_cfg(&idp)], "").await.unwrap();
    assert!(found.pub_keys.get("k1").is_some() && found.pub_keys.get("k2").is_some());
    assert!(found.pub_keys.get("k3").is_none());
}

#[test]
fn default_expiration_follows_the_requested_seconds() {
    let _e = clean();
    assert_eq!(openid::get_default_expiration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(openid::get_default_expiration("900").unwrap(), Duration::from_secs(900));
    assert_eq!(openid::get_default_expiration("31536000").unwrap(), Duration::from_secs(31_536_000));
    for bad in ["899", "31536001", "abc", "-5", "1.5"] {
        assert!(openid::get_default_expiration(bad).is_err(), "{bad}");
    }
}

#[test]
fn default_expiration_follows_the_sts_duration_variable_when_set() {
    let _e = env_with(&[(config::ENV_SRV_STS_DURATION, "2h")]);
    // with the variable set the server default wins over the request
    assert_eq!(openid::get_default_expiration("900").unwrap(), Duration::from_secs(7200));
    assert_eq!(openid::get_default_expiration("").unwrap(), Duration::from_secs(7200));
}

#[test]
fn a_sts_duration_outside_the_allowed_range_is_invalid() {
    for (variable, valid) in [("1m", false), ("15m", true), ("8760h", true), ("8761h", false)] {
        let _e = env_with(&[(config::ENV_SRV_STS_DURATION, variable)]);
        assert_eq!(openid::get_default_expiration("").is_ok(), valid, "{variable}");
    }
}

#[test]
fn an_unparsable_sts_duration_variable_counts_as_one_hour() {
    let _e = env_with(&[(config::ENV_SRV_STS_DURATION, "soon")]);
    assert_eq!(openid::get_default_expiration("900").unwrap(), Duration::from_secs(3600));
}

#[tokio::test]
async fn claim_providers_have_no_role_arn_and_use_the_subject_as_the_user_id_unless_told_otherwise() {
    let _e = clean();
    let idp = Idp::start();
    let found = lookup(&[&claim_cfg(&idp)], "").await.unwrap();
    assert_eq!(found.provider_cfgs["_"].get_role_arn(), "");
    assert_eq!(found.get_user_id_claim("_"), "sub");
    let list = found.get_config_list(&cfg(&[&claim_cfg(&idp)])).unwrap();
    assert_eq!((list[0].enabled, list[0].role_arn.as_str()), (true, ""));
    // without providers there is nothing to enable, and nothing is reported for an unknown entry
    let mut off = found.duplicate();
    off.enabled = false;
    assert!(!off.provider_enabled());
    let none = openid::Config::default();
    let info = none.get_config_info(&cfg(&[]), "_").unwrap();
    assert!(info.iter().all(|entry| entry.key != "enable"), "{info:?}");
}

#[test]
fn the_openid_sub_system_is_enabled_by_its_config_url() {
    let mut kvs = openid::DEFAULT_KVS.clone();
    assert!(!openid::enabled(&kvs));
    kvs.set("config_url", "https://idp.example.org/.well-known/openid-configuration");
    assert!(openid::enabled(&kvs));
}
