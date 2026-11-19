//! A fake OpenID provider: discovery document, JWKS (one ES256 key, kid `k1`), user-info and a Keycloak-style admin
//! API behind one in-process HTTP server, plus a minter for signed ID tokens.
use crate::http::{HttpServer, Req, Resp};
use base64::Engine as _;
use s3lite_auth::jwt_v4 as jwt;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

pub const KID: &str = "k1";

/// What the provider answers; tests change it between requests.
pub struct State {
    pub discovery_status: u16,
    pub jwks_status: u16,
    pub jwks_uri: bool,
    /// raw answers instead of the discovery document and the key set
    pub discovery_body: Option<String>,
    pub jwks_body: Option<String>,
    /// where the discovery document says the JWKS and the token endpoint are (default: this server)
    pub jwks_base: Option<String>,
    pub token_endpoint: Option<String>,
    /// what the Keycloak token endpoint answers instead of the access token document
    pub kc_login_body: Option<String>,
    pub scopes: Vec<String>,
    pub keys: Vec<Value>,
    pub userinfo_status: u16,
    pub userinfo_endpoint: bool,
    pub userinfo: Value,
    /// access token the Keycloak token endpoint hands out next
    pub kc_token: String,
    /// access token the Keycloak admin API accepts
    pub kc_valid_token: String,
    pub kc_user: Value,
}

pub struct Idp {
    pub srv: HttpServer,
    pub sk: p256::ecdsa::SigningKey,
    pub state: Arc<Mutex<State>>,
}

pub fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub fn jwk_of(sk: &p256::ecdsa::SigningKey, kid: &str) -> Value {
    let pt = sk.verifying_key().to_sec1_point(false);
    json!({"kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": kid, "x": b64(pt.x().unwrap()), "y": b64(pt.y().unwrap())})
}

impl Idp {
    pub fn start() -> Idp {
        let sk = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
        let state = Arc::new(Mutex::new(State {
            discovery_status: 200,
            jwks_status: 200,
            jwks_uri: true,
            discovery_body: None,
            jwks_body: None,
            jwks_base: None,
            token_endpoint: None,
            kc_login_body: None,
            scopes: vec!["openid".into(), "profile".into()],
            keys: vec![jwk_of(&sk, KID)],
            userinfo_status: 200,
            userinfo_endpoint: true,
            userinfo: json!({"sub": "u1", "email": "u1@example.org"}),
            kc_token: "kc-token-1".into(),
            kc_valid_token: "kc-token-1".into(),
            kc_user: json!({"id": "u1", "username": "alice", "enabled": true}),
        }));
        let st = state.clone();
        let server = HttpServer::start(move |base, request| respond(&st, base, request));
        Idp { srv: server, sk, state }
    }

    pub fn config_url(&self) -> String {
        format!("{}/.well-known/openid-configuration", self.srv.base())
    }

    /// An ES256 ID token with the given claims, `kid` header `kid`.
    pub fn token_with_kid(&self, claims: Value, kid: &str) -> String {
        let signing_method = jwt::get_signing_method("ES256").unwrap();
        let claims: jwt::MapClaims = claims.as_object().unwrap().clone();
        let mut test_jwt = jwt::new_with_claims(&*signing_method, &claims);
        test_jwt.header.insert("kid".into(), json!(kid));
        test_jwt.signed_string(Box::new(jwt::EcdsaPrivateKey::P256(self.sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap()
    }

    pub fn token(&self, claims: Value) -> String {
        self.token_with_kid(claims, KID)
    }
}

fn respond(st: &Mutex<State>, base: &str, request: &Req) -> Resp {
    let test_text = st.lock().unwrap();
    match (request.method.as_str(), request.path()) {
        ("GET", "/.well-known/openid-configuration") if test_text.discovery_status != 200 => Resp::text(test_text.discovery_status, "no discovery"),
        ("GET", "/.well-known/openid-configuration") if test_text.discovery_body.is_some() => Resp::text(200, test_text.discovery_body.as_deref().unwrap_or_default()),
        ("GET", "/.well-known/openid-configuration") => Resp::json(200, &discovery(&test_text, base)),
        ("GET", "/keys") if test_text.jwks_status != 200 => Resp::text(test_text.jwks_status, "no keys"),
        ("GET", "/keys") if test_text.jwks_body.is_some() => Resp::text(200, test_text.jwks_body.as_deref().unwrap_or_default()),
        ("GET", "/keys") => Resp::json(200, &json!({ "keys": test_text.keys })),
        ("POST", "/userinfo") if test_text.userinfo_status != 200 => Resp::text(test_text.userinfo_status, "denied"),
        ("POST", "/userinfo") => Resp::json(200, &test_text.userinfo),
        ("POST", "/token") => match &test_text.kc_login_body {
            Some(body) => Resp::text(200, body),
            None => Resp::json(200, &json!({"access_token": test_text.kc_token, "expires_in": 60})),
        },
        ("GET", part) if part.starts_with("/admin/realms/") => keycloak_user(&test_text, request),
        _ => Resp::text(404, "not found"),
    }
}

fn discovery(state: &State, base: &str) -> Value {
    let mut data = json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/auth"),
        "scopes_supported": state.scopes,
        "id_token_signing_alg_values_supported": ["ES256"],
    });
    if let Some(endpoint) = state.token_endpoint.clone().or_else(|| Some(format!("{base}/token"))).filter(|endpoint| !endpoint.is_empty()) {
        data["token_endpoint"] = json!(endpoint);
    }
    if state.userinfo_endpoint {
        data["userinfo_endpoint"] = json!(format!("{base}/userinfo"));
    }
    if state.jwks_uri {
        data["jwks_uri"] = json!(format!("{}/keys", state.jwks_base.as_deref().unwrap_or(base)));
    }
    data
}

fn keycloak_user(state: &State, request: &Req) -> Resp {
    let want = format!("Bearer {}", state.kc_valid_token);
    if request.header("authorization") != Some(want.as_str()) {
        return Resp::empty(401);
    }
    if request.path().contains("/realms/boom/") {
        return Resp::text(500, "kaput");
    }
    if request.path().ends_with("/users/missing") {
        return Resp::empty(404);
    }
    if request.path().ends_with("/users/partial") {
        return Resp::json(206, &state.kc_user);
    }
    Resp::json(200, &state.kc_user)
}
