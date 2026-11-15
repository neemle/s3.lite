//! PORT OF go-src/internal/config/identity/openid/jwks.go (130 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use base64::Engine;
use num_bigint::BigUint;

/// Stand-in for Go's `crypto.PublicKey` (any) as produced by JWKS.DecodePublicKey.
#[derive(Clone, Debug)]
pub enum crypto_PublicKey {
    /// *rsa.PublicKey
    Rsa { N: BigUint, E: i64 },
    /// *ecdsa.PublicKey (Curve = "P-224" | "P-256" | "P-384" | "P-521")
    Ecdsa { Curve: String, X: BigUint, Y: BigUint },
    /// ed25519.PublicKey
    Ed25519(Vec<u8>),
}

impl crypto_PublicKey {
    /// to_jwt_key converts the decoded JWK into the key type the jwt_v4 signing methods verify with.
    pub fn to_jwt_key(&self) -> crate::internal::jwt_v4::PublicKey {
        use crate::internal::jwt_v4 as jwt;
        match self {
            crypto_PublicKey::Rsa { N, E } => {
                let n = rsa::BigUint::from_bytes_be(&N.to_bytes_be());
                let e = rsa::BigUint::from(*E as u64);
                // Go keeps an invalid *rsa.PublicKey and fails in the verification: an unusable key never verifies.
                match rsa::RsaPublicKey::new(n, e) {
                    Ok(k) => jwt::PublicKey::Rsa(k),
                    Err(_) => jwt::PublicKey::Ecdsa(jwt::EcdsaPublicKey::Invalid),
                }
            }
            crypto_PublicKey::Ecdsa { Curve, X, Y } => {
                jwt::PublicKey::Ecdsa(jwt::EcdsaPublicKey::FromXY(Curve, &X.to_bytes_be(), &Y.to_bytes_be()))
            }
            crypto_PublicKey::Ed25519(b) => jwt::PublicKey::Ed25519(b.clone()),
        }
    }
}

/// JWKS - https://tools.ietf.org/html/rfc7517
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct JWKS {
    #[serde(rename = "keys", default, skip_serializing_if = "Vec::is_empty")]
    pub Keys: Vec<JWKS>,

    #[serde(rename = "kty", default)]
    pub Kty: String,
    #[serde(rename = "use", default, skip_serializing_if = "String::is_empty")]
    pub Use: String,
    #[serde(rename = "kid", default, skip_serializing_if = "String::is_empty")]
    pub Kid: String,
    #[serde(rename = "alg", default, skip_serializing_if = "String::is_empty")]
    pub Alg: String,

    #[serde(rename = "crv", default, skip_serializing_if = "String::is_empty")]
    pub Crv: String,
    #[serde(rename = "x", default, skip_serializing_if = "String::is_empty")]
    pub X: String,
    #[serde(rename = "y", default, skip_serializing_if = "String::is_empty")]
    pub Y: String,
    #[serde(rename = "d", default, skip_serializing_if = "String::is_empty")]
    pub D: String,
    #[serde(rename = "n", default, skip_serializing_if = "String::is_empty")]
    pub N: String,
    #[serde(rename = "e", default, skip_serializing_if = "String::is_empty")]
    pub E: String,
    #[serde(rename = "k", default, skip_serializing_if = "String::is_empty")]
    pub K: String,
}

pub fn errMalformedJWKRSAKey() -> Error {
    anyhow!("malformed JWK RSA key")
}
pub fn errMalformedJWKECKey() -> Error {
    anyhow!("malformed JWK EC key")
}

impl JWKS {
    /// DecodePublicKey - decodes JSON Web Key (JWK) as public key
    pub fn DecodePublicKey(&self) -> Result<crypto_PublicKey> {
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        match self.Kty.as_str() {
            "RSA" => {
                if self.N == "" || self.E == "" {
                    return Err(errMalformedJWKRSAKey());
                }

                // decode exponent
                let ebuf = match b64.decode(&self.E) {
                    Ok(b) => b,
                    Err(_) => return Err(errMalformedJWKRSAKey()),
                };

                let nbuf = match b64.decode(&self.N) {
                    Ok(b) => b,
                    Err(_) => return Err(errMalformedJWKRSAKey()),
                };

                let n = BigUint::from_bytes_be(&nbuf);
                let e = BigUint::from_bytes_be(&ebuf);

                use num_traits::ToPrimitive;
                Ok(crypto_PublicKey::Rsa {
                    E: e.to_i64().unwrap_or(0),
                    N: n,
                })
            }
            "EC" => {
                if self.Crv == "" || self.X == "" || self.Y == "" {
                    return Err(errMalformedJWKECKey());
                }

                let curve: &str;
                match self.Crv.as_str() {
                    "P-224" => curve = "P-224",
                    "P-256" => curve = "P-256",
                    "P-384" => curve = "P-384",
                    "P-521" => curve = "P-521",
                    _ => return Err(anyhow!("Unknown curve type: {}", self.Crv)),
                }

                let xbuf = match b64.decode(&self.X) {
                    Ok(b) => b,
                    Err(_) => return Err(errMalformedJWKECKey()),
                };

                let ybuf = match b64.decode(&self.Y) {
                    Ok(b) => b,
                    Err(_) => return Err(errMalformedJWKECKey()),
                };

                let x = BigUint::from_bytes_be(&xbuf);
                let y = BigUint::from_bytes_be(&ybuf);

                Ok(crypto_PublicKey::Ecdsa {
                    Curve: curve.to_string(),
                    X: x,
                    Y: y,
                })
            }
            _ => {
                if self.Alg == "EdDSA" && self.Crv == "Ed25519" && self.X != "" {
                    let pb = match b64.decode(&self.X) {
                        Ok(b) => b,
                        Err(_) => return Err(errMalformedJWKECKey()),
                    };
                    return Ok(crypto_PublicKey::Ed25519(pb));
                }
                Err(anyhow!("Unknown JWK key type {}", self.Kty))
            }
        }
    }
}
