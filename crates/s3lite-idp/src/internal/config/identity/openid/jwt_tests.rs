use super::*;
use crate::internal::config::endpoint::tests::{interrupted_reply, reply, with_http};
use crate::internal::config::identity::openid::providercfg::ProviderCfg;
use serde_json::{Map, Value, json};
use std::time::Duration;

const DURATION_NAMES: [&str; 3] = ["S3LITE_STS_DURATION", "MINIO_STS_DURATION", "SILO_STS_DURATION"];

pub(super) struct DurationEnvironment {
    _lock: parking_lot::MutexGuard<'static, ()>,
}

impl DurationEnvironment {
    pub(super) fn without_override() -> Self {
        let guard = Self { _lock: s3lite_kernel::pkg::env::lock_set_env() };
        for name in DURATION_NAMES {
            s3lite_kernel::pkg::envname::override_var(name, None);
        }
        guard
    }
}

impl Drop for DurationEnvironment {
    fn drop(&mut self) {
        for name in DURATION_NAMES {
            s3lite_kernel::pkg::envname::drop_override(name);
        }
    }
}

#[test]
fn startup_registers_every_sha3_signing_variant_allowed_by_the_token_parser() {
    use crate::internal::config::identity::openid::{ecdsa_sha3_contrib, rsa_sha3_contrib};

    ecdsa_sha3_contrib::init();
    rsa_sha3_contrib::init();
    let parser = new_jwt_parser();
    for algorithm in ["ES3256", "ES3384", "ES3512", "RS3256", "RS3384", "RS3512"] {
        assert_eq!(base_claims::get_signing_method(algorithm).unwrap().alg(), algorithm);
        assert!(parser.valid_methods.iter().any(|registered| registered == algorithm));
    }
}

#[test]
fn claims_require_an_audience_and_allow_a_matching_authorized_party() {
    let client = "s3-backups".to_string();
    for accepted in [
        json!({"aud": "s3-backups"}),
        json!({"aud": ["reporting", "s3-backups"]}),
        json!({"aud": "reporting", "azp": "s3-backups"}),
    ] {
        check_audience(accepted.as_object().unwrap(), &client).unwrap();
    }
    for (rejected, claim) in [
        (json!({"azp": "s3-backups"}), "aud"),
        (json!({"aud": 42, "azp": "s3-backups"}), "aud"),
        (json!({"aud": "S3-backups"}), "azp"),
        (json!({"aud": "reporting", "azp": "web-console"}), "azp"),
    ] {
        let error = check_audience(rejected.as_object().unwrap(), &client).unwrap_err();
        assert!(error.to_string().contains(&format!("`{claim}` claim invalid")));
    }
}

#[test]
fn published_keys_are_shared_between_config_copies_and_selected_by_kid() {
    let fixtures: Value =
        serde_json::from_str(include_str!("../../../../../tests/fixtures/reference_jwt/tokens.json")).unwrap();
    let config = Config::default();
    let copy = config.duplicate();
    let role = arn::new_iam_role_arn("backup-provider", "eu-west-1").unwrap();
    let published = &fixtures[0]["jwks"];
    let kid = published["keys"][0]["kid"].as_str().unwrap();
    assert!(copy.pub_keys.get(kid).is_none());
    config
        .pub_keys
        .parse_and_add(&role, &serde_json::to_vec(published).unwrap())
        .unwrap();
    assert!(matches!(copy.pub_keys.get(kid), Some(CryptoPublicKey::Rsa { .. })));
    let signing_method = base_claims::get_signing_method("RS256").unwrap();
    let mut token = base_claims::new(signing_method.as_ref());
    assert_eq!(
        copy.public_key_of(&role, &token).err().unwrap().to_string(),
        "Invalid kid value <nil>"
    );
    token.header.insert("kid".into(), json!(123));
    assert_eq!(
        copy.public_key_of(&role, &token).err().unwrap().to_string(),
        "Invalid kid value 123"
    );
    token.header.insert("kid".into(), json!(kid));
    assert!(matches!(copy.public_key_of(&role, &token).unwrap(), base_claims::PublicKey::Rsa(_)));
    let bad_document = br#"{"keys":[{"kid":"incomplete","kty":"RSA","n":"AQ"}]}"#;
    assert!(config.pub_keys.parse_and_add(&role, b"{").is_err());
    assert!(config.pub_keys.parse_and_add(&role, bad_document).is_err());
    assert!(copy.pub_keys.get("incomplete").is_none());
    token.header.insert("kid".into(), json!("incomplete"));
    assert_eq!(
        copy.public_key_of(&role, &token).err().unwrap().to_string(),
        "No public key found for kid incomplete"
    );
    assert!(copy.pub_keys.get(kid).is_some());
}

#[tokio::test]
async fn token_validation_refuses_a_removed_provider_and_requires_the_userinfo_token() {
    let role = arn::new_iam_role_arn("backup-provider", "eu-west-1").unwrap();
    let mut config = Config::default();
    let mut claims = Map::new();
    let error = config
        .ensure_valid(role.clone(), LoginTokens::default(), &mut claims)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("does not exist"));
    assert!(claims.is_empty());
    assert!(config.populate_public_key(role.clone()).await.is_err());
    config
        .update_userinfo_claims(role.clone(), "", &mut claims)
        .await
        .unwrap();

    config.arn_provider_cfgs_map.insert(
        role.clone(),
        Arc::new(ProviderCfg {
            claim_userinfo: true,
            ..Default::default()
        }),
    );
    let error = config.update_userinfo_claims(role, "", &mut claims).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "access_token is mandatory if user_info claim is enabled"
    );
    assert!(claims.is_empty());
}

#[tokio::test]
async fn a_failed_verification_refreshes_keys_once_and_keeps_fetch_and_body_errors() {
    let role = arn::new_iam_role_arn("backup-provider", "eu-west-1").unwrap();
    let mut config = Config::default();
    config.arn_provider_cfgs_map.insert(role.clone(), Arc::new(ProviderCfg {
        jwks_url: xnet::parse_httpurl("https://issuer.example/keys").unwrap(),
        ..Default::default()
    }));
    let invalid = LoginTokens { id_token: "unparseable-token", ..Default::default() };
    let mut claims = Map::new();

    let status = with_http(|request| async move {
        assert_eq!(request.url().path(), "/keys");
        Ok(reply(503, ""))
    }, config.ensure_valid(role.clone(), invalid, &mut claims)).await.unwrap_err();
    assert_eq!(status.to_string(), "503 Service Unavailable");
    let interrupted = with_http(|_| async { Ok(interrupted_reply()) }, config.populate_public_key(role.clone())).await.unwrap_err();
    assert!(interrupted.downcast_ref::<reqwest::Error>().is_some());
    let fetch_error = with_http(|_| async { Err(anyhow!("JWKS endpoint disconnected")) }, config.populate_public_key(role.clone())).await.unwrap_err();
    assert_eq!(fetch_error.to_string(), "JWKS endpoint disconnected");
    let invalid = with_http(|_| async { Ok(reply(200, r#"{"keys":[]}"#)) },
        config.ensure_valid(role.clone(), invalid, &mut claims),
    ).await.unwrap_err();
    assert!(invalid.to_string().contains("segments"), "{invalid:#}");
    assert!(claims.is_empty());
}

#[tokio::test]
async fn a_valid_signature_does_not_override_session_limits_or_userinfo_errors() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};

    let _environment = DurationEnvironment::without_override();
    let role = arn::new_iam_role_arn("reports", "eu-west-1").unwrap();
    let mut config = Config::default();
    config.arn_provider_cfgs_map.insert(role.clone(), Arc::new(ProviderCfg {
        client_id: "reports".into(),
        claim_userinfo: true,
        discovery_doc: DiscoveryDoc { user_info_endpoint: "https://issuer.example/userinfo".into(), ..Default::default() },
        ..Default::default()
    }));
    let key = p256::ecdsa::SigningKey::from_slice(&[41; 32]).unwrap();
    let point = key.verifying_key().to_sec1_point(false);
    let document = json!({"keys":[{
        "kid":"reports-key", "kty":"EC", "crv":"P-256",
        "x":URL_SAFE_NO_PAD.encode(point.x().unwrap()), "y":URL_SAFE_NO_PAD.encode(point.y().unwrap()),
    }]});
    config.pub_keys.parse_and_add(&role, &serde_json::to_vec(&document).unwrap()).unwrap();
    let algorithm = base_claims::get_signing_method("ES256").unwrap();
    let claims = json!({"sub":"staff", "aud":"reports", "exp":Timestamp::now().timestamp() + 600});
    let mut token = base_claims::new_with_claims(algorithm.as_ref(), claims.as_object().unwrap());
    token.header.insert("kid".into(), json!("reports-key"));
    let signer: Box<dyn std::any::Any + Send + Sync> = Box::new(base_claims::EcdsaPrivateKey::P256(key));
    let signed = token.signed_string(signer).unwrap();
    let mut received = Map::new();

    let duration = LoginTokens { id_token: &signed, duration_seconds: "899", ..Default::default() };
    let error = config.ensure_valid(role.clone(), duration, &mut received).await.unwrap_err();
    assert!(error.downcast_ref::<auth::CredentialError>().is_some());

    let userinfo = LoginTokens { id_token: &signed, access_token: "session-token", ..Default::default() };
    let error = with_http(|request| async move {
        assert_eq!(request.url().path(), "/userinfo");
        Ok(reply(503, ""))
    }, config.ensure_valid(role, userinfo, &mut received)).await.unwrap_err();
    assert_eq!(error.to_string(), "503 Service Unavailable");
}

#[tokio::test]
async fn discovery_errors_are_reported_for_transport_status_body_and_document_failures() {
    let url = xnet::parse_httpurl("https://issuer.example/discovery").unwrap();
    let client = reqwest::Client::new();
    let connection = with_http(|_| async { Err(anyhow!("discovery unavailable")) },
        parse_discovery_doc(&url, &client, None),
    ).await.err().unwrap();
    assert_eq!(connection.to_string(), "discovery unavailable");
    let status = with_http(|_| async { Ok(reply(503, "")) }, parse_discovery_doc(&url, &client, None)).await.err().unwrap();
    assert!(status.to_string().contains("503 Service Unavailable"));
    let body = with_http(|_| async { Ok(interrupted_reply()) }, parse_discovery_doc(&url, &client, None)).await.err().unwrap();
    assert!(body.downcast_ref::<reqwest::Error>().is_some());
    let malformed = with_http(|_| async { Ok(reply(200, "{")) }, parse_discovery_doc(&url, &client, None)).await.err().unwrap();
    assert!(malformed.downcast_ref::<serde_json::Error>().is_some());
}

#[test]
fn updating_claims_respects_the_sts_duration_setting_and_preserves_rejected_expiry() {
    use s3lite_kernel::pkg::envname;

    let _environment = DurationEnvironment::without_override();
    assert_eq!(get_default_expiration("").unwrap(), Duration::from_secs(3600));
    assert_eq!(get_default_expiration("900").unwrap(), Duration::from_secs(900));
    for invalid in ["899", "31536001", "15m"] {
        assert!(get_default_expiration(invalid).is_err());
    }
    let mut claims = Map::from_iter([("exp".to_string(), json!(""))]);
    let error = update_claims_expiry("", &mut claims).unwrap_err();
    assert!(error.downcast_ref::<ErrTokenExpiredT>().is_some());
    assert_eq!(claims["exp"], "");

    claims.insert("exp".into(), json!("1700000000"));
    update_claims_expiry("", &mut claims).unwrap();
    assert_eq!(claims["exp"], "1700000000");
    claims.insert("exp".into(), json!(false));
    assert!(update_claims_expiry("900", &mut claims).is_err());

    claims.insert("exp".into(), json!(1_700_000_000));
    update_claims_expiry("", &mut claims).unwrap();
    assert_eq!(claims["exp"], 1_700_000_000);
    envname::override_var(DURATION_NAMES[0], Some("-30m"));
    assert!(update_claims_expiry("900", &mut claims).is_err());
    assert_eq!(claims["exp"], 1_700_000_000);
    envname::override_var(DURATION_NAMES[0], Some("10000h"));
    assert!(get_default_expiration("").is_err());
    envname::override_var(DURATION_NAMES[0], Some("30m"));
    let earliest = (Timestamp::now() + Duration::from_secs(1800)).timestamp();
    update_claims_expiry("900", &mut claims).unwrap();
    let latest = (Timestamp::now() + Duration::from_secs(1800)).timestamp();
    assert!((earliest..=latest).contains(&claims["exp"].as_i64().unwrap()));
}
