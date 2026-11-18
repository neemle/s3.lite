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
    let mut c = cfg(&[&line]);
    let o = openid::lookup_config(&mut c, Some(client()), None, "").await.unwrap();
    (idp, o)
}

async fn validate(o: &openid::Config, token: &str, access: &str, dsecs: &str) -> (anyhow::Result<()>, Map<String, Value>) {
    let mut m = Map::new();
    let r = o.ensure_valid(DUMMY_ROLE_ARN.clone(), LoginTokens { id_token: token, access_token: access, duration_seconds: dsecs }, &mut m).await;
    (r, m)
}

#[tokio::test]
async fn a_token_signed_by_the_published_key_is_valid_and_fills_the_claims() {
    let _e = clean();
    let (idp, o) = setup("").await;
    let (r, m) = validate(&o, &idp.token(claims(json!("cid"))), "", "").await;
    r.unwrap();
    assert_eq!(m["sub"], json!("u1"));
    assert_eq!(m["policy"], json!("readwrite"));
    assert_eq!(idp.srv.requests_to("/keys").len(), 1, "no JWKS refresh for a known key");
}

#[tokio::test]
async fn the_client_id_may_be_one_of_several_audiences_or_the_authorized_party() {
    let _e = clean();
    let (idp, o) = setup("").await;
    validate(&o, &idp.token(claims(json!(["other", "cid"]))), "", "").await.0.unwrap();

    let mut c = claims(json!("someone-else"));
    c["azp"] = json!("cid");
    validate(&o, &idp.token(c), "", "").await.0.unwrap();

    let mut c = claims(json!("someone-else"));
    c["azp"] = json!("not-cid");
    let e = validate(&o, &idp.token(c), "", "").await.0.unwrap_err().to_string();
    assert!(e.contains("`azp` claim invalid"), "{e}");

    let e = validate(&o, &idp.token(claims(json!("someone-else"))), "", "").await.0.unwrap_err().to_string();
    assert!(e.contains("`azp` claim invalid"), "{e}");

    let mut c = claims(json!("x"));
    c.as_object_mut().unwrap().remove("aud");
    let e = validate(&o, &idp.token(c), "", "").await.0.unwrap_err().to_string();
    assert!(e.contains("`aud` claim invalid"), "{e}");
}

#[tokio::test]
async fn an_expired_token_is_rejected_after_one_jwks_refresh() {
    let _e = clean();
    let (idp, o) = setup("").await;
    let mut c = claims(json!("cid"));
    c["exp"] = json!(now() - 3600);
    let e = validate(&o, &idp.token(c), "", "").await.0.unwrap_err().to_string();
    assert!(e.contains("expired"), "{e}");
    assert_eq!(idp.srv.requests_to("/keys").len(), 2, "one refresh before giving up");
}

#[tokio::test]
async fn an_unknown_kid_fails_when_the_key_set_cannot_be_refreshed() {
    let _e = clean();
    let (idp, o) = setup("").await;
    let rotated = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
    idp.state.lock().unwrap().jwks_status = 503;
    let e = validate(&o, &jwt_with(&rotated, "k2", claims(json!("cid"))), "", "").await.0.unwrap_err().to_string();
    assert!(e.contains("503"), "{e}");
}

#[tokio::test]
async fn a_key_rotation_is_picked_up_on_the_first_unknown_kid() {
    let _e = clean();
    let (idp, o) = setup("").await;
    let rotated = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
    let m = jwt_with(&rotated, "k2", claims(json!("cid")));
    // not published yet: unknown kid, still unknown after the refresh
    let e = validate(&o, &m, "", "").await.0.unwrap_err().to_string();
    assert!(e.contains("No public key found for kid k2"), "{e}");
    // published: the refresh inside Validate finds it
    idp.state.lock().unwrap().keys.push(jwk_of(&rotated, "k2"));
    validate(&o, &m, "", "").await.0.unwrap();
    assert!(o.pub_keys.get("k2").is_some());
}

fn jwt_with(sk: &p256::ecdsa::SigningKey, kid: &str, claims: Value) -> String {
    use s3lite_auth::jwt_v4 as jwt;
    let m = jwt::get_signing_method("ES256").unwrap();
    let mut t = jwt::new_with_claims(&*m, &claims.as_object().unwrap().clone());
    t.header.insert("kid".into(), json!(kid));
    t.signed_string(Box::new(jwt::EcdsaPrivateKey::P256(sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap()
}

#[tokio::test]
async fn a_token_signed_by_another_key_under_a_known_kid_is_rejected() {
    let _e = clean();
    let (_idp, o) = setup("").await;
    let attacker = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
    let token = jwt_with(&attacker, "k1", claims(json!("cid")));
    assert!(validate(&o, &token, "", "").await.0.is_err());
}

#[tokio::test]
async fn tokens_with_a_missing_kid_or_a_foreign_algorithm_are_rejected() {
    use s3lite_auth::jwt_v4 as jwt;
    let _e = clean();
    let (idp, o) = setup("").await;
    // no kid header
    let m = jwt::get_signing_method("ES256").unwrap();
    let cl = claims(json!("cid")).as_object().unwrap().clone();
    let token = jwt::new_with_claims(&*m, &cl)
        .signed_string(Box::new(jwt::EcdsaPrivateKey::P256(idp.sk.clone())) as Box<dyn std::any::Any + Send + Sync>)
        .unwrap();
    let e = validate(&o, &token, "", "").await.0.unwrap_err().to_string();
    assert!(e.contains("Invalid kid value"), "{e}");
    // a kid that is not a string
    let mut numeric = jwt::new_with_claims(&*m, &cl);
    numeric.header.insert("kid".into(), json!(5));
    let token = numeric.signed_string(Box::new(jwt::EcdsaPrivateKey::P256(idp.sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap();
    let e = validate(&o, &token, "", "").await.0.unwrap_err().to_string();
    assert_eq!(e, "Invalid kid value 5");
    // HS256 is not in the list of accepted methods
    let hs = jwt::get_signing_method("HS256").unwrap();
    let token = jwt::new_with_claims(&*hs, &cl).signed_string(b"secret".to_vec()).unwrap();
    let e = validate(&o, &token, "", "").await.0.unwrap_err().to_string();
    assert!(e.contains("signing method HS256 is invalid"), "{e}");
    // garbage
    assert!(validate(&o, "not-a-jwt", "", "").await.0.is_err());
}

#[tokio::test]
async fn an_unknown_role_arn_is_reported() {
    let _e = clean();
    let (idp, o) = setup("").await;
    let other = s3lite_kernel::domain::kernel::arn::new_iam_role_arn("nope", "").unwrap();
    let mut m = Map::new();
    let e = o.ensure_valid(other.clone(), LoginTokens { id_token: &idp.token(claims(json!("cid"))), ..Default::default() }, &mut m).await.unwrap_err().to_string();
    assert_eq!(e, format!("Role {} does not exist", other));
}

#[tokio::test]
async fn a_requested_duration_replaces_the_expiry_claim() {
    let _e = clean();
    let (idp, o) = setup("").await;
    let (r, m) = validate(&o, &idp.token(claims(json!("cid"))), "", "1800").await;
    r.unwrap();
    let exp = m["exp"].as_i64().unwrap();
    assert!((exp - (now() + 1800)).abs() <= 5, "exp {exp}");
    // outside 900s..365d
    let e = validate(&o, &idp.token(claims(json!("cid"))), "", "100").await.0.unwrap_err().to_string();
    assert_eq!(e, "invalid token expiry");
    // an unparsable duration
    assert!(validate(&o, &idp.token(claims(json!("cid"))), "", "soon").await.0.is_err());
}

#[test]
fn claims_expiry_helper_rejects_empty_and_keeps_or_replaces_the_value() {
    let _e = clean();
    let mut m = json!({"exp": ""}).as_object().unwrap().clone();
    assert_eq!(openid::update_claims_expiry("", &mut m).unwrap_err().to_string(), "token expired");
    let mut m = json!({"exp": 123}).as_object().unwrap().clone();
    openid::update_claims_expiry("", &mut m).unwrap();
    assert_eq!(m["exp"], json!(123));
    openid::update_claims_expiry("900", &mut m).unwrap();
    assert!((m["exp"].as_i64().unwrap() - (now() + 900)).abs() <= 5);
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
    let (idp, o) = setup("claim_userinfo=on").await;
    let tok = idp.token(claims(json!("cid")));
    let e = validate(&o, &tok, "", "").await.0.unwrap_err().to_string();
    assert_eq!(e, "access_token is mandatory if user_info claim is enabled");

    idp.state.lock().unwrap().userinfo = json!({"sub": "other", "email": "u1@example.org", "groups": ["g1"]});
    let (r, m) = validate(&o, &tok, "access-1", "").await;
    r.unwrap();
    assert_eq!(m["sub"], json!("u1"), "the token claim wins");
    assert_eq!(m["email"], json!("u1@example.org"));
    assert_eq!(m["groups"], json!(["g1"]));
    assert_eq!(idp.srv.requests_to("/userinfo")[0].header("authorization"), Some("Bearer access-1"));

    let request = &idp.srv.requests_to("/userinfo")[0];
    assert_eq!((request.method.as_str(), request.header("content-type")), ("POST", Some("application/x-www-form-urlencoded")));

    idp.state.lock().unwrap().userinfo_status = 401;
    let e = validate(&o, &tok, "access-1", "").await.0.unwrap_err().to_string();
    assert!(e.contains("401"), "{e}");
    idp.state.lock().unwrap().userinfo_status = 200;
    idp.state.lock().unwrap().userinfo = json!(["not", "an", "object"]);
    assert!(validate(&o, &tok, "access-1", "").await.0.is_err());
    // an access token that cannot travel in a header
    assert!(validate(&o, &tok, "bad
token", "").await.0.is_err());
}

#[tokio::test]
async fn a_provider_without_a_user_info_endpoint_cannot_supply_claims() {
    let _e = clean();
    let idp = Idp::start();
    idp.state.lock().unwrap().userinfo_endpoint = false;
    let line = format!("identity_openid config_url={} client_id=cid client_secret=sec claim_userinfo=on", idp.config_url());
    let mut c = cfg(&[&line]);
    let o = openid::lookup_config(&mut c, Some(client()), None, "").await.unwrap();
    assert!(validate(&o, &idp.token(claims(json!("cid"))), "access-1", "").await.0.is_err());
}

#[tokio::test]
async fn populating_the_keys_is_skipped_without_a_jwks_url_and_fails_on_bad_documents() {
    let _e = clean();
    let (idp, o) = setup("").await;
    idp.state.lock().unwrap().jwks_status = 500;
    assert!(o.populate_public_key(DUMMY_ROLE_ARN.clone()).await.is_err());
    idp.state.lock().unwrap().jwks_status = 200;
    idp.state.lock().unwrap().keys = vec![json!({"kty": "EC", "crv": "P-256", "kid": "bad"})];
    let e = o.populate_public_key(DUMMY_ROLE_ARN.clone()).await.unwrap_err().to_string();
    assert_eq!(e, "malformed JWK EC key");
}
