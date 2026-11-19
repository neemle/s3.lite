//! `openid::Config::Validate`: ID-token verification against the provider's JWKS, key rotation, audience and
//! authorized-party rules, expiry handling and user-info claims.
use crate::common::{cfg, clean, client};
use crate::idp::{jwk_of, Idp};
use s3lite_idp::internal::config::identity::openid::{self, LoginTokens, DUMMY_ROLE_ARN};
use serde_json::{json, Map, Value};

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

fn claims(aud: Value) -> Value {
    json!({"sub": "u1", "aud": aud, "exp": now() + 3600, "policy": "readwrite"})
}

async fn setup(extra: &str) -> (Idp, openid::Config) {
    let idp = Idp::start();
    let line = format!("identity_openid config_url={} client_id=cid client_secret=sec {extra}", idp.config_url());
    let mut test_cfg = cfg(&[&line]);
    let config = openid::lookup_config(&mut test_cfg, Some(client()), None, "").await.unwrap();
    (idp, config)
}

async fn validate(config: &openid::Config, token: &str, access: &str, dsecs: &str) -> (anyhow::Result<()>, Map<String, Value>) {
    let mut map = Map::new();
    let ensure_valid = config.ensure_valid(DUMMY_ROLE_ARN.clone(), LoginTokens { id_token: token, access_token: access, duration_seconds: dsecs }, &mut map).await;
    (ensure_valid, map)
}

#[tokio::test]
async fn a_token_signed_by_the_published_key_is_valid_and_fills_the_claims() {
    let _e = clean();
    let (idp, config) = setup("").await;
    let (value, message) = validate(&config, &idp.token(claims(json!("cid"))), "", "").await;
    value.unwrap();
    assert_eq!(message["sub"], json!("u1"));
    assert_eq!(message["policy"], json!("readwrite"));
    assert_eq!(idp.srv.requests_to("/keys").len(), 1, "no JWKS refresh for a known key");
}

#[tokio::test]
async fn the_client_id_may_be_one_of_several_audiences_or_the_authorized_party() {
    let _e = clean();
    let (idp, config) = setup("").await;
    validate(&config, &idp.token(claims(json!(["other", "cid"]))), "", "").await.0.unwrap();

    let mut test_claims = claims(json!("someone-else"));
    test_claims["azp"] = json!("cid");
    validate(&config, &idp.token(test_claims), "", "").await.0.unwrap();

    let mut test_claims = claims(json!("someone-else"));
    test_claims["azp"] = json!("not-cid");
    let error = validate(&config, &idp.token(test_claims), "", "").await.0.unwrap_err().to_string();
    assert!(error.contains("`azp` claim invalid"), "{error}");

    let error = validate(&config, &idp.token(claims(json!("someone-else"))), "", "").await.0.unwrap_err().to_string();
    assert!(error.contains("`azp` claim invalid"), "{error}");

    let mut test_claims = claims(json!("x"));
    test_claims.as_object_mut().unwrap().remove("aud");
    let error = validate(&config, &idp.token(test_claims), "", "").await.0.unwrap_err().to_string();
    assert!(error.contains("`aud` claim invalid"), "{error}");
}

#[tokio::test]
async fn an_expired_token_is_rejected_after_one_jwks_refresh() {
    let _e = clean();
    let (idp, config) = setup("").await;
    let mut test_claims = claims(json!("cid"));
    test_claims["exp"] = json!(now() - 3600);
    let error = validate(&config, &idp.token(test_claims), "", "").await.0.unwrap_err().to_string();
    assert!(error.contains("expired"), "{error}");
    assert_eq!(idp.srv.requests_to("/keys").len(), 2, "one refresh before giving up");
}

#[tokio::test]
async fn an_unknown_kid_fails_when_the_key_set_cannot_be_refreshed() {
    let _e = clean();
    let (idp, config) = setup("").await;
    let rotated = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
    idp.state.lock().unwrap().jwks_status = 503;
    let error = validate(&config, &jwt_with(&rotated, "k2", claims(json!("cid"))), "", "").await.0.unwrap_err().to_string();
    assert!(error.contains("503"), "{error}");
}

#[tokio::test]
async fn a_key_rotation_is_picked_up_on_the_first_unknown_kid() {
    let _e = clean();
    let (idp, config) = setup("").await;
    let rotated = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
    let test_jwt_with = jwt_with(&rotated, "k2", claims(json!("cid")));
    // not published yet: unknown kid, still unknown after the refresh
    let error = validate(&config, &test_jwt_with, "", "").await.0.unwrap_err().to_string();
    assert!(error.contains("No public key found for kid k2"), "{error}");
    // published: the refresh inside Validate finds it
    idp.state.lock().unwrap().keys.push(jwk_of(&rotated, "k2"));
    validate(&config, &test_jwt_with, "", "").await.0.unwrap();
    assert!(config.pub_keys.get("k2").is_some());
}

fn jwt_with(sk: &p256::ecdsa::SigningKey, kid: &str, claims: Value) -> String {
    use s3lite_auth::jwt_v4 as jwt;
    let signing_method = jwt::get_signing_method("ES256").unwrap();
    let mut test_jwt = jwt::new_with_claims(&*signing_method, &claims.as_object().unwrap().clone());
    test_jwt.header.insert("kid".into(), json!(kid));
    test_jwt.signed_string(Box::new(jwt::EcdsaPrivateKey::P256(sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap()
}

#[tokio::test]
async fn a_token_signed_by_another_key_under_a_known_kid_is_rejected() {
    let _e = clean();
    let (_idp, config) = setup("").await;
    let attacker = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
    let token = jwt_with(&attacker, "k1", claims(json!("cid")));
    assert!(validate(&config, &token, "", "").await.0.is_err());
}

#[tokio::test]
async fn tokens_with_a_missing_kid_or_a_foreign_algorithm_are_rejected() {
    use s3lite_auth::jwt_v4 as jwt;
    let _e = clean();
    let (idp, config) = setup("").await;
    // no kid header
    let signing_method = jwt::get_signing_method("ES256").unwrap();
    let cl = claims(json!("cid")).as_object().unwrap().clone();
    let token = jwt::new_with_claims(&*signing_method, &cl)
        .signed_string(Box::new(jwt::EcdsaPrivateKey::P256(idp.sk.clone())) as Box<dyn std::any::Any + Send + Sync>)
        .unwrap();
    let error = validate(&config, &token, "", "").await.0.unwrap_err().to_string();
    assert!(error.contains("Invalid kid value"), "{error}");
    // a kid that is not a string
    let mut numeric = jwt::new_with_claims(&*signing_method, &cl);
    numeric.header.insert("kid".into(), json!(5));
    let token = numeric.signed_string(Box::new(jwt::EcdsaPrivateKey::P256(idp.sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap();
    let error = validate(&config, &token, "", "").await.0.unwrap_err().to_string();
    assert_eq!(error, "Invalid kid value 5");
    // HS256 is not in the list of accepted methods
    let hs = jwt::get_signing_method("HS256").unwrap();
    let token = jwt::new_with_claims(&*hs, &cl).signed_string(b"secret".to_vec()).unwrap();
    let error = validate(&config, &token, "", "").await.0.unwrap_err().to_string();
    assert!(error.contains("signing method HS256 is invalid"), "{error}");
    // garbage
    assert!(validate(&config, "not-a-jwt", "", "").await.0.is_err());
}

#[tokio::test]
async fn an_unknown_role_arn_is_reported() {
    let _e = clean();
    let (idp, config) = setup("").await;
    let other = s3lite_kernel::domain::kernel::arn::new_iam_role_arn("nope", "").unwrap();
    let mut map = Map::new();
    let error = config.ensure_valid(other.clone(), LoginTokens { id_token: &idp.token(claims(json!("cid"))), ..Default::default() }, &mut map).await.unwrap_err().to_string();
    assert_eq!(error, format!("Role {} does not exist", other));
}

#[tokio::test]
async fn a_requested_duration_replaces_the_expiry_claim() {
    let _e = clean();
    let (idp, config) = setup("").await;
    let (value, message) = validate(&config, &idp.token(claims(json!("cid"))), "", "1800").await;
    value.unwrap();
    let exp = message["exp"].as_i64().unwrap();
    assert!((exp - (now() + 1800)).abs() <= 5, "exp {exp}");
    // outside 900s..365d
    let error = validate(&config, &idp.token(claims(json!("cid"))), "", "100").await.0.unwrap_err().to_string();
    assert_eq!(error, "invalid token expiry");
    // an unparsable duration
    assert!(validate(&config, &idp.token(claims(json!("cid"))), "", "soon").await.0.is_err());
}

#[test]
fn claims_expiry_helper_rejects_empty_and_keeps_or_replaces_the_value() {
    let _e = clean();
    let mut message = json!({"exp": ""}).as_object().unwrap().clone();
    assert_eq!(openid::update_claims_expiry("", &mut message).unwrap_err().to_string(), "token expired");
    let mut message = json!({"exp": 123}).as_object().unwrap().clone();
    openid::update_claims_expiry("", &mut message).unwrap();
    assert_eq!(message["exp"], json!(123));
    openid::update_claims_expiry("900", &mut message).unwrap();
    assert!((message["exp"].as_i64().unwrap() - (now() + 900)).abs() <= 5);
    // a missing expiry counts as 0 (Go: ExpToInt64(nil)): the requested duration still applies
    let mut none = Map::new();
    openid::update_claims_expiry("900", &mut none).unwrap();
    assert!((none["exp"].as_i64().unwrap() - (now() + 900)).abs() <= 5);
    // an expiry that is a non-empty string is not looked at when no duration is requested
    let mut text = json!({"exp": "tomorrow"}).as_object().unwrap().clone();
    openid::update_claims_expiry("", &mut text).unwrap();
    // a non-numeric expiry is invalid
    let mut bad = json!({"exp": [1]}).as_object().unwrap().clone();
    assert_eq!(openid::update_claims_expiry("900", &mut bad).unwrap_err().to_string(), "invalid token expiry");
}

#[tokio::test]
async fn user_info_claims_are_merged_without_overwriting_the_token_claims() {
    let _e = clean();
    let (idp, config) = setup("claim_userinfo=on").await;
    let tok = idp.token(claims(json!("cid")));
    let error = validate(&config, &tok, "", "").await.0.unwrap_err().to_string();
    assert_eq!(error, "access_token is mandatory if user_info claim is enabled");

    idp.state.lock().unwrap().userinfo = json!({"sub": "other", "email": "u1@example.org", "groups": ["g1"]});
    let (value, message) = validate(&config, &tok, "access-1", "").await;
    value.unwrap();
    assert_eq!(message["sub"], json!("u1"), "the token claim wins");
    assert_eq!(message["email"], json!("u1@example.org"));
    assert_eq!(message["groups"], json!(["g1"]));
    assert_eq!(idp.srv.requests_to("/userinfo")[0].header("authorization"), Some("Bearer access-1"));

    let request = &idp.srv.requests_to("/userinfo")[0];
    assert_eq!((request.method.as_str(), request.header("content-type")), ("POST", Some("application/x-www-form-urlencoded")));

    idp.state.lock().unwrap().userinfo_status = 401;
    let error = validate(&config, &tok, "access-1", "").await.0.unwrap_err().to_string();
    assert!(error.contains("401"), "{error}");
    idp.state.lock().unwrap().userinfo_status = 200;
    idp.state.lock().unwrap().userinfo = json!(["not", "an", "object"]);
    assert!(validate(&config, &tok, "access-1", "").await.0.is_err());
    // an access token that cannot travel in a header
    assert!(validate(&config, &tok, "bad
token", "").await.0.is_err());
}

#[tokio::test]
async fn a_provider_without_a_user_info_endpoint_cannot_supply_claims() {
    let _e = clean();
    let idp = Idp::start();
    idp.state.lock().unwrap().userinfo_endpoint = false;
    let line = format!("identity_openid config_url={} client_id=cid client_secret=sec claim_userinfo=on", idp.config_url());
    let mut test_cfg = cfg(&[&line]);
    let config = openid::lookup_config(&mut test_cfg, Some(client()), None, "").await.unwrap();
    assert!(validate(&config, &idp.token(claims(json!("cid"))), "access-1", "").await.0.is_err());
}

#[tokio::test]
async fn populating_the_keys_is_skipped_without_a_jwks_url_and_fails_on_bad_documents() {
    let _e = clean();
    let (idp, config) = setup("").await;
    idp.state.lock().unwrap().jwks_status = 500;
    assert!(config.populate_public_key(DUMMY_ROLE_ARN.clone()).await.is_err());
    idp.state.lock().unwrap().jwks_status = 200;
    idp.state.lock().unwrap().keys = vec![json!({"kty": "EC", "crv": "P-256", "kid": "bad"})];
    let error = config.populate_public_key(DUMMY_ROLE_ARN.clone()).await.unwrap_err().to_string();
    assert_eq!(error, "malformed JWK EC key");
}
