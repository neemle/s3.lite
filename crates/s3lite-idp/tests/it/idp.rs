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
            scopes: vec!["openid".into(), "profile".into()],
            keys: vec![jwk_of(&sk, KID)],
            userinfo_status: 200,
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
        let m = jwt::get_signing_method("ES256").unwrap();
        let claims: jwt::MapClaims = claims.as_object().unwrap().clone();
        let mut t = jwt::new_with_claims(&*m, &claims);
        t.header.insert("kid".into(), json!(kid));
        t.signed_string(Box::new(jwt::EcdsaPrivateKey::P256(self.sk.clone())) as Box<dyn std::any::Any + Send + Sync>).unwrap()
    }

    pub fn token(&self, claims: Value) -> String {
        self.token_with_kid(claims, KID)
    }
}

fn respond(st: &Mutex<State>, base: &str, request: &Req) -> Resp {
    let s = st.lock().unwrap();
    match (request.method.as_str(), request.path()) {
        ("GET", "/.well-known/openid-configuration") if s.discovery_status != 200 => Resp::text(s.discovery_status, "no discovery"),
        ("GET", "/.well-known/openid-configuration") => Resp::json(200, &discovery(&s, base)),
        ("GET", "/keys") if s.jwks_status != 200 => Resp::text(s.jwks_status, "no keys"),
        ("GET", "/keys") => Resp::json(200, &json!({ "keys": s.keys })),
        ("POST", "/userinfo") if s.userinfo_status != 200 => Resp::text(s.userinfo_status, "denied"),
        ("POST", "/userinfo") => Resp::json(200, &s.userinfo),
        ("POST", "/token") => Resp::json(200, &json!({"access_token": s.kc_token, "expires_in": 60})),
        ("GET", p) if p.starts_with("/admin/realms/") => keycloak_user(&s, request),
        _ => Resp::text(404, "not found"),
    }
}

fn discovery(s: &State, base: &str) -> Value {
    let mut d = json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/auth"),
        "token_endpoint": format!("{base}/token"),
        "userinfo_endpoint": format!("{base}/userinfo"),
        "scopes_supported": s.scopes,
        "id_token_signing_alg_values_supported": ["ES256"],
    });
    if s.jwks_uri {
        d["jwks_uri"] = json!(format!("{base}/keys"));
    }
    d
}

fn keycloak_user(s: &State, request: &Req) -> Resp {
    let want = format!("Bearer {}", s.kc_valid_token);
    if request.header("authorization") != Some(want.as_str()) {
        return Resp::empty(401);
    }
    if request.path().contains("/realms/boom/") {
        return Resp::text(500, "kaput");
    }
    if request.path().ends_with("/users/missing") {
        return Resp::empty(404);
    }
    Resp::json(200, &s.kc_user)
}
