//! Shared helpers: independent token builders (HMAC computed with the `hmac` crate, not with the code under test).
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use hmac::{Hmac, Mac};

pub fn b64(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

/// HMAC of `data` under `key` with the hash that belongs to the JWT algorithm name (`HS256`, `HS384`, `HS512`).
pub fn hs_sum(alg: &str, key: &[u8], data: &[u8]) -> Vec<u8> {
    fn run<M: Mac + hmac::digest::KeyInit>(key: &[u8], data: &[u8]) -> Vec<u8> {
        let mut mac = <M as hmac::KeyInit>::new_from_slice(key).unwrap();
        mac.update(data);
        mac.finalize().into_bytes().to_vec()
    }
    match alg {
        "HS256" => run::<Hmac<sha2::Sha256>>(key, data),
        "HS384" => run::<Hmac<sha2::Sha384>>(key, data),
        "HS512" => run::<Hmac<sha2::Sha512>>(key, data),
        other => panic!("unsupported test algorithm {other}"),
    }
}

/// A compact JWS: `header.payload.signature` with the given header JSON, payload JSON and signing key.
pub fn token_with_header(alg_for_mac: &str, header: &str, payload: &str, key: &[u8]) -> String {
    let signing = format!("{}.{}", b64(header.as_bytes()), b64(payload.as_bytes()));
    let signal = hs_sum(alg_for_mac, key, signing.as_bytes());
    format!("{}.{}", signing, b64(&signal))
}

/// A signed HMAC token whose header names `alg`.
pub fn hs_token(alg: &str, payload: &str, key: &[u8]) -> String {
    token_with_header(alg, &format!(r#"{{"alg":"{alg}","typ":"JWT"}}"#), payload, key)
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

/// Parses, validates and verifies a token into `MapClaims` (the claims are returned beside the token).
pub fn parse_text<K: std::any::Any, F: Fn(&s3lite_auth::jwt_v4::Token) -> anyhow::Result<K>>(
    token: &str,
    key_func: F,
) -> anyhow::Result<(s3lite_auth::jwt_v4::Token, s3lite_auth::jwt_v4::MapClaims)> {
    let mut claims = s3lite_auth::jwt_v4::MapClaims::new();
    let parsed = s3lite_auth::jwt_v4::Parser::default().parse_with_claims(token, &mut claims, key_func)?;
    Ok((parsed, claims))
}
