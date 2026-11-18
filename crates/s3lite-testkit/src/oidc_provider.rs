//! A fake OpenID provider: discovery document, JWKS (one ES256 key, kid `k1`), user-info and a Keycloak-style admin
//! API behind one in-process HTTP server, plus a minter for signed ID tokens.
use crate::http_server::{HttpServer, Req, Resp};
use base64::Engine as _;
use p256::ecdsa::signature::hazmat::PrehashSigner as _;
use serde_json::{json, Value};
use sha2::Digest as _;
use std::sync::{Arc, Mutex};

pub const KID: &str = "k1";

/// What the provider answers; tests change it between requests.
pub struct State {
    pub discovery_status: u16,
    pub jwks_status: u16,
    pub jwks_uri: bool,
    pub scopes: Vec<String>,
    pub keys: Vec<Value>,
    pub userinfo_status: u16,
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

pub fn jwk_of(signing_key: &p256::ecdsa::SigningKey, kid: &str) -> Value {
    let point = signing_key.verifying_key().to_sec1_point(false);
    json!({"kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": kid, "x": b64(point.x().unwrap()), "y": b64(point.y().unwrap())})
}

impl Idp {
    pub fn start() -> Idp {
        let signing_key = <p256::ecdsa::SigningKey as p256::elliptic_curve::Generate>::generate_from_rng(&mut rand::rng());
        let state = Arc::new(Mutex::new(State {
            discovery_status: 200,
            jwks_status: 200,
            jwks_uri: true,
            scopes: vec!["openid".into(), "profile".into()],
            keys: vec![jwk_of(&signing_key, KID)],
            userinfo_status: 200,
            userinfo: json!({"sub": "u1", "email": "u1@example.org"}),
            kc_token: "kc-token-1".into(),
            kc_valid_token: "kc-token-1".into(),
            kc_user: json!({"id": "u1", "username": "alice", "enabled": true}),
        }));
        let shared_state = state.clone();
        let server = HttpServer::start(move |base, request| respond(&shared_state, base, request));
        Idp { srv: server, sk: signing_key, state }
    }

    pub fn config_url(&self) -> String {
        format!("{}/.well-known/openid-configuration", self.srv.base())
    }

    /// An ES256 ID token with the given claims, `kid` header `kid`.
    pub fn token_with_kid(&self, claims: Value, kid: &str) -> String {
        let header = json!({"alg": "ES256", "typ": "JWT", "kid": kid});
        let signing_input = format!("{}.{}", b64(header.to_string().as_bytes()), b64(claims.to_string().as_bytes()));
        let signature: p256::ecdsa::Signature = self.sk.sign_prehash(&sha2::Sha256::digest(signing_input.as_bytes())[..]).unwrap();
        format!("{signing_input}.{}", b64(&signature.to_bytes()))
    }

    pub fn token(&self, claims: Value) -> String {
        self.token_with_kid(claims, KID)
    }
}

fn respond(shared: &Mutex<State>, base: &str, request: &Req) -> Resp {
    let state = shared.lock().unwrap();
    match (request.method.as_str(), request.path()) {
        ("GET", "/.well-known/openid-configuration") if state.discovery_status != 200 => Resp::text(state.discovery_status, "no discovery"),
        ("GET", "/.well-known/openid-configuration") => Resp::json(200, &discovery(&state, base)),
        ("GET", "/keys") if state.jwks_status != 200 => Resp::text(state.jwks_status, "no keys"),
        ("GET", "/keys") => Resp::json(200, &json!({ "keys": state.keys })),
        ("POST", "/userinfo") if state.userinfo_status != 200 => Resp::text(state.userinfo_status, "denied"),
        ("POST", "/userinfo") => Resp::json(200, &state.userinfo),
        ("POST", "/token") => Resp::json(200, &json!({"access_token": state.kc_token, "expires_in": 60})),
        ("GET", path) if path.starts_with("/admin/realms/") => keycloak_user(&state, request),
        _ => Resp::text(404, "not found"),
    }
}

fn discovery(state: &State, base: &str) -> Value {
    let mut document = json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/auth"),
        "token_endpoint": format!("{base}/token"),
        "userinfo_endpoint": format!("{base}/userinfo"),
        "scopes_supported": state.scopes,
        "id_token_signing_alg_values_supported": ["ES256"],
    });
    if state.jwks_uri {
        document["jwks_uri"] = json!(format!("{base}/keys"));
    }
    document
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
    Resp::json(200, &state.kc_user)
}
