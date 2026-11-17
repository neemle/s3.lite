//! OpenID Connect: discovery, JWKS retrieval, role ARNs, provider listing, settings and claim helpers, against an
//! in-process provider (`idp.rs`).
use crate::common::{cfg, clean, client, env_with};
use crate::idp::{b64, jwk_of, Idp, KID};
use s3lite_config::internal::config;
use s3lite_idp::internal::config::identity::openid::{self, crypto_PublicKey, DummyRoleARN};
use s3lite_kernel::domain::kernel::arn;
use serde_json::json;
use sha1::Digest;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

async fn lookup(lines: &[&str], region: &str) -> anyhow::Result<openid::Config> {
    let mut c = cfg(lines);
    openid::LookupConfig(&mut c, Some(client()), None, region).await
}

async fn lookup_err(lines: &[&str]) -> String {
    lookup(lines, "").await.err().unwrap_or_else(|| panic!("{lines:?} must fail")).to_string()
}

fn claim_cfg(idp: &Idp) -> String {
    format!("identity_openid config_url={} client_id=cid client_secret=sec", idp.config_url())
}

fn role_arn_of(client_id: &str, region: &str) -> arn::ARN {
    let id = b64(&sha1::Sha1::digest(client_id.as_bytes()));
    arn::NewIAMRoleARN(&id, region).unwrap()
}

#[tokio::test]
async fn discovery_and_jwks_are_fetched_once_and_the_key_is_decoded() {
    let _e = clean();
    let idp = Idp::start();
    let c = lookup(&[&claim_cfg(&idp)], "us-east-1").await.unwrap();
    assert!(c.Enabled);
    assert_eq!(c.ProviderCfgs.len(), 1);
    let p = &c.ProviderCfgs["_"];
    assert_eq!(p.DiscoveryDoc.Issuer, idp.srv.base());
    assert_eq!(p.DiscoveryDoc.JwksURI, format!("{}/keys", idp.srv.base()));
    assert_eq!(p.DiscoveryDoc.UserInfoEndpoint, format!("{}/userinfo", idp.srv.base()));
    assert_eq!(p.DiscoveryDoc.ScopesSupported, vec!["openid", "profile"]);
    assert_eq!(p.JWKS.URL.as_ref().unwrap().String(), format!("{}/keys", idp.srv.base()));
    assert_eq!(idp.srv.requests_to("/.well-known/openid-configuration").len(), 1);
    assert_eq!(idp.srv.requests_to("/keys").len(), 1);
    match c.pubKeys.get(KID).expect("key k1 loaded") {
        crypto_PublicKey::Ecdsa { Curve, .. } => assert_eq!(Curve, "P-256"),
        other => panic!("unexpected key {other:?}"),
    }
    // a claim-based provider is registered under the dummy ARN, has no vendor provider and no role info
    assert!(c.arnProviderCfgsMap.contains_key(&*DummyRoleARN));
    assert!(c.GetRoleInfo().is_none());
    assert!(!c.ProviderEnabled());
    assert_eq!(c.GetIAMPolicyClaimName(), "policy");
}

#[tokio::test]
async fn nothing_configured_is_enabled_with_no_providers() {
    let _e = clean();
    let c = lookup(&[], "").await.unwrap();
    assert!(c.Enabled);
    assert!(c.ProviderCfgs.is_empty());
    assert_eq!(c.GetIAMPolicyClaimName(), "");
    assert_eq!(c.GetUserIDClaim("_"), "");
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
    let c = lookup(&["identity_openid client_id=stored client_secret=s config_url=http://127.0.0.1:1/never"], "").await.unwrap();
    assert_eq!(c.ProviderCfgs["_"].ClientID, "env-client");
    assert_eq!(c.GetIAMPolicyClaimName(), "idp:groups");
    assert_eq!(c.GetUserIDClaim("_"), "email");
    assert_eq!(c.GetUserReadableClaim("_"), "");
}

#[tokio::test]
async fn role_policy_derives_a_stable_arn_from_the_client_id() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("identity_openid:corp config_url={} client_id=my-client client_secret=s3cr3t role_policy=readwrite", idp.config_url());
    let c = lookup(&[&line], "eu-west-1").await.unwrap();
    let want = role_arn_of("my-client", "eu-west-1");
    assert_eq!(c.ProviderCfgs["corp"].GetRoleArn(), want.String());
    assert_eq!(c.arnProviderCfgsMap.len(), 1);
    assert!(c.arnProviderCfgsMap.contains_key(&want));
    let roles = c.GetRoleInfo().expect("role based provider");
    assert_eq!(roles.get(&want).map(String::as_str), Some("readwrite"));
    // no claim based provider
    assert_eq!(c.GetIAMPolicyClaimName(), "");
    // the same client id gives the same ARN on a second start
    let again = lookup(&[&line], "eu-west-1").await.unwrap();
    assert_eq!(again.ProviderCfgs["corp"].GetRoleArn(), want.String());

    let list = c.GetConfigList(&cfg(&[&line])).unwrap();
    // the always present default target is listed too, as disabled
    let by_name: HashMap<&str, _> = list.iter().map(|i| (i.Name.as_str(), i)).collect();
    assert_eq!(list.len(), 2);
    assert_eq!((by_name["corp"].Type.as_str(), by_name["corp"].Enabled), ("openid", true));
    assert_eq!(by_name["corp"].RoleARN, want.String());
    assert!(!by_name["_"].Enabled && by_name["_"].RoleARN.is_empty());
}

#[tokio::test]
async fn settings_expose_hashed_secrets_per_role_and_for_the_claim_provider() {
    use sha2::Digest as _;
    let _e = clean();
    let idp = Idp::start();
    let url = idp.config_url();
    let role = format!("identity_openid:r config_url={url} client_id=c-role client_secret=role-secret role_policy=p1");
    let claim = format!("identity_openid:c config_url={url} client_id=c-claim client_secret=claim-secret claim_userinfo=off");
    let c = lookup(&[&role, &claim], "us-east-1").await.unwrap();
    let st = c.GetSettings();
    let hashed = |s: &str| b64(&sha2::Sha256::digest(s.as_bytes()));
    assert_eq!(st.ClaimProvider.ClientID, "c-claim");
    assert_eq!(st.ClaimProvider.HashedClientSecret, hashed("claim-secret"));
    let roles = st.Roles.expect("roles");
    let r = &roles[&role_arn_of("c-role", "us-east-1").String()];
    assert_eq!((r.RolePolicy.as_str(), r.ClientID.as_str()), ("p1", "c-role"));
    assert_eq!(r.HashedClientSecret, hashed("role-secret"));
    assert!(!r.ClaimUserinfoEnabled);
    // a disabled configuration reports nothing
    let mut off = c.Clone();
    off.Enabled = false;
    assert!(off.GetSettings().Roles.is_none());
}

#[tokio::test]
async fn scopes_replace_the_scopes_of_the_discovery_document() {
    let _e = clean();
    let idp = Idp::start();
    let line = format!("{} scopes=\"openid, email\"", claim_cfg(&idp));
    let c = lookup(&[&line], "").await.unwrap();
    assert_eq!(c.ProviderCfgs["_"].DiscoveryDoc.ScopesSupported, vec!["openid", "email"]);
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
        let e = lookup_err(&[line]).await;
        assert!(e.contains(want), "{line}: {e}");
    }
    assert!(!lookup_err(&["identity_openid client_id=a client_secret=s config_url=not-a-url"]).await.is_empty());
}

#[tokio::test]
async fn duplicate_client_ids_and_two_claim_providers_are_rejected() {
    let _e = clean();
    let idp = Idp::start();
    let url = idp.config_url();
    let dup = [format!("identity_openid:a config_url={url} client_id=same client_secret=s role_policy=p"), format!("identity_openid:b config_url={url} client_id=same client_secret=s role_policy=q")];
    let e = lookup_err(&[&dup[0], &dup[1]]).await;
    assert!(e.contains("Client ID same is present with multiple OpenID configurations"), "{e}");

    let two = [format!("identity_openid:a config_url={url} client_id=one client_secret=s"), format!("identity_openid:b config_url={url} client_id=two client_secret=s")];
    let e = lookup_err(&[&two[0], &two[1]]).await;
    assert_eq!(e, "Only one OpenID provider can be configured if not using role policy mapping");
    // role based providers can be combined
    let ok = [format!("identity_openid:a config_url={url} client_id=one client_secret=s role_policy=p"), format!("identity_openid:b config_url={url} client_id=two client_secret=s role_policy=q")];
    let c = lookup(&[&ok[0], &ok[1]], "").await.unwrap();
    assert_eq!(c.arnProviderCfgsMap.len(), 2);
    assert_eq!(c.GetRoleInfo().unwrap().len(), 2);
}

#[tokio::test]
async fn explicit_enable_off_skips_a_provider_and_deprecated_keys_are_dropped() {
    let _e = clean();
    let idp = Idp::start();
    let off = "identity_openid:x config_url=http://127.0.0.1:1/dead client_id=dead client_secret=s enable=off";
    let mut c = cfg(&[off, &claim_cfg(&idp)]);
    // jwks_url is a removed key: LookupConfig strips it instead of failing the key validation
    c.get_mut(config::IdentityOpenIDSubSys).unwrap().get_mut("_").unwrap().Set("jwks_url", "http://127.0.0.1:1/ignored");
    let r = openid::LookupConfig(&mut c, Some(client()), None, "").await.unwrap();
    assert_eq!(r.ProviderCfgs.len(), 1);
    assert!(r.ProviderCfgs.contains_key("_") && !r.ProviderCfgs.contains_key("x"));
    // enable=maybe is not a boolean
    assert!(!lookup_err(&["identity_openid enable=maybe"]).await.is_empty());
}

#[tokio::test]
async fn a_discovery_failure_fails_the_lookup() {
    let _e = clean();
    let idp = Idp::start();
    idp.state.lock().unwrap().discovery_status = 503;
    let e = lookup_err(&[&claim_cfg(&idp)]).await;
    assert!(e.contains("unexpected error returned by") && e.contains("503"), "{e}");

    idp.state.lock().unwrap().discovery_status = 200;
    idp.state.lock().unwrap().jwks_uri = false;
    let e = lookup_err(&[&claim_cfg(&idp)]).await;
    assert!(e.contains("no JWKS URI found in your provider's discovery doc"), "{e}");

    idp.state.lock().unwrap().jwks_uri = true;
    idp.state.lock().unwrap().jwks_status = 500;
    let e = lookup_err(&[&claim_cfg(&idp)]).await;
    assert!(e.contains("500"), "{e}");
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
    let mut c = cfg(&[&claim_cfg(&idp)]);
    openid::LookupConfig(&mut c, Some(client()), Some(hook), "").await.unwrap();
    assert_eq!(n.load(Ordering::SeqCst), 2, "discovery + JWKS");
}

#[tokio::test]
async fn config_info_reports_stored_and_env_values_sorted_by_key() {
    let idp = Idp::start();
    let url = idp.config_url();
    let _e = env_with(&[("S3LITE_IDENTITY_OPENID_DISPLAY_NAME_corp", "Corp SSO")]);
    let line = format!("identity_openid:corp config_url={url} client_id=cid client_secret=s role_policy=rw");
    let s = cfg(&[&line]);
    let c = lookup(&[&line], "us-east-1").await.unwrap();
    let info = c.GetConfigInfo(&s, "corp").unwrap();
    let keys: Vec<&str> = info.iter().map(|i| i.Key.as_str()).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    let by = |k: &str| info.iter().find(|i| i.Key == k).unwrap_or_else(|| panic!("missing {k}"));
    assert_eq!(by("client_id").Value, "cid");
    assert!(by("client_id").IsCfg && !by("client_id").IsEnv);
    assert!(by("display_name").IsEnv && by("display_name").Value == "Corp SSO");
    assert_eq!(by("roleARN").Value, role_arn_of("cid", "us-east-1").String());
    assert!(!by("roleARN").IsCfg);
    // the enable flag comes from the live configuration
    assert_eq!(by("enable").Value, "on");
    assert_eq!(c.GetConfigInfo(&s, "nope").err().unwrap().to_string(), "provider configuration not found");
}

#[tokio::test]
async fn user_info_posts_the_bearer_token_and_returns_the_claims() {
    let _e = clean();
    let idp = Idp::start();
    let c = lookup(&[&claim_cfg(&idp)], "").await.unwrap();
    let p = &c.ProviderCfgs["_"];
    let claims = p.UserInfo("tok-1", Some(client())).await.unwrap();
    assert_eq!(claims["sub"], json!("u1"));
    assert_eq!(claims["email"], json!("u1@example.org"));
    let reqs = idp.srv.requests_to("/userinfo");
    assert_eq!(reqs[0].method, "POST");
    assert_eq!(reqs[0].header("authorization"), Some("Bearer tok-1"));
    assert_eq!(reqs[0].header("content-type"), Some("application/x-www-form-urlencoded"));

    idp.state.lock().unwrap().userinfo_status = 401;
    let e = p.UserInfo("tok-1", Some(client())).await.err().unwrap().to_string();
    assert!(e.contains("401"), "{e}");
    idp.state.lock().unwrap().userinfo_status = 200;
    idp.state.lock().unwrap().userinfo = json!(["not", "an", "object"]);
    assert!(p.UserInfo("tok-1", Some(client())).await.is_err());

    let none = openid::providerCfg::default();
    assert_eq!(none.UserInfo("t", None).await.err().unwrap().to_string(), "openid not configured");
}

#[tokio::test]
async fn jwks_documents_with_several_keys_load_every_key() {
    let _e = clean();
    let idp = Idp::start();
    let other = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
    idp.state.lock().unwrap().keys.push(jwk_of(&other, "k2"));
    let c = lookup(&[&claim_cfg(&idp)], "").await.unwrap();
    assert!(c.pubKeys.get("k1").is_some() && c.pubKeys.get("k2").is_some());
    assert!(c.pubKeys.get("k3").is_none());
}

#[test]
fn default_expiration_follows_the_requested_seconds() {
    let _e = clean();
    assert_eq!(openid::GetDefaultExpiration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(openid::GetDefaultExpiration("900").unwrap(), Duration::from_secs(900));
    assert_eq!(openid::GetDefaultExpiration("31536000").unwrap(), Duration::from_secs(31_536_000));
    for bad in ["899", "31536001", "abc", "-5", "1.5"] {
        assert!(openid::GetDefaultExpiration(bad).is_err(), "{bad}");
    }
}

#[test]
fn default_expiration_follows_the_sts_duration_variable_when_set() {
    let _e = env_with(&[(config::EnvSrvStsDuration, "2h")]);
    // with the variable set the server default wins over the request
    assert_eq!(openid::GetDefaultExpiration("900").unwrap(), Duration::from_secs(7200));
    assert_eq!(openid::GetDefaultExpiration("").unwrap(), Duration::from_secs(7200));
}

#[test]
fn a_sts_duration_below_the_minimum_is_invalid() {
    let _e = env_with(&[(config::EnvSrvStsDuration, "1m")]);
    assert!(openid::GetDefaultExpiration("").is_err());
}
