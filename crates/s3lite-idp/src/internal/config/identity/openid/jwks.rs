//! PORT OF go-src/internal/config/identity/openid/jwks.go (130 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::Deserialize;
use base64::Engine;
use num_bigint::BigUint;

#[cfg(test)]
#[path = "jwks_tests.rs"]
mod tests;

/// Stand-in for Go's `crypto.PublicKey` (any) as produced by JWKS.DecodePublicKey.
#[derive(Clone, Debug)]
pub enum CryptoPublicKey {
    /// *rsa.PublicKey
    Rsa { n: BigUint, public_exponent: i64 },
    /// *ecdsa.PublicKey (Curve = "P-224" | "P-256" | "P-384" | "P-521")
    Ecdsa { curve: String, x: BigUint, y: BigUint },
    /// ed25519.PublicKey
    Ed25519(Vec<u8>),
}

impl CryptoPublicKey {
    /// to_jwt_key converts the decoded JWK into the key type the jwt_v4 signing methods verify with.
    pub fn to_jwt_key(&self) -> crate::internal::jwt_v4::PublicKey {
        use crate::internal::jwt_v4 as jwt;
        match self {
            CryptoPublicKey::Rsa { n: modulus, public_exponent: exponent } => {
                let n = rsa::BigUint::from_bytes_be(&modulus.to_bytes_be());
                let exponent_big = rsa::BigUint::from(*exponent as u64);
                // Go keeps an invalid *rsa.PublicKey and fails in the verification: an unusable key never verifies.
                match rsa::RsaPublicKey::new(n, exponent_big) {
                    Ok(k) => jwt::PublicKey::Rsa(k),
                    Err(_) => jwt::PublicKey::Ecdsa(jwt::EcdsaPublicKey::Invalid),
                }
            }
            CryptoPublicKey::Ecdsa { curve, x, y } => {
                jwt::PublicKey::Ecdsa(jwt::EcdsaPublicKey::from_xy(curve, &x.to_bytes_be(), &y.to_bytes_be()))
            }
            CryptoPublicKey::Ed25519(bytes) => jwt::PublicKey::Ed25519(bytes.clone()),
        }
    }
}

/// JWKS - https://tools.ietf.org/html/rfc7517 (the members of a key set and of a key that the verification uses)
#[derive(Default, Deserialize)]
pub struct JWKS {
    #[serde(rename = "keys", default)]
    pub keys: Vec<JWKS>,

    #[serde(rename = "kty", default)]
    pub kty: String,
    #[serde(rename = "kid", default)]
    pub kid: String,
    #[serde(rename = "alg", default)]
    pub alg: String,

    #[serde(rename = "crv", default)]
    pub crv: String,
    #[serde(rename = "x", default)]
    pub x: String,
    #[serde(rename = "y", default)]
    pub y: String,
    #[serde(rename = "n", default)]
    pub n: String,
    #[serde(rename = "e", default)]
    pub public_exponent: String,
}

pub(crate) fn err_malformed_jwkrsa_key() -> Error {
    anyhow!("malformed JWK RSA key")
}
pub(crate) fn err_malformed_jwkec_key() -> Error {
    anyhow!("malformed JWK EC key")
}

// base64url (unpadded) member of a key; None for an empty or malformed one.
fn decode_member(text: &str) -> Option<Vec<u8>> {
    if text.is_empty() {
        return None;
    }
    base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(text).ok()
}

impl JWKS {
    fn decode_rsa_key(&self) -> Result<CryptoPublicKey> {
        let (Some(exponent_bytes), Some(modulus_bytes)) = (decode_member(&self.public_exponent), decode_member(&self.n)) else {
            return Err(err_malformed_jwkrsa_key());
        };

        use num_traits::ToPrimitive;
        Ok(CryptoPublicKey::Rsa {
            public_exponent: BigUint::from_bytes_be(&exponent_bytes).to_i64().unwrap_or(0),
            n: BigUint::from_bytes_be(&modulus_bytes),
        })
    }

    fn decode_ec_key(&self) -> Result<CryptoPublicKey> {
        if self.crv.is_empty() || self.x.is_empty() || self.y.is_empty() {
            return Err(err_malformed_jwkec_key());
        }

        if !matches!(self.crv.as_str(), "P-224" | "P-256" | "P-384" | "P-521") {
            return Err(anyhow!("Unknown curve type: {}", self.crv));
        }

        let (Some(x_bytes), Some(y_bytes)) = (decode_member(&self.x), decode_member(&self.y)) else {
            return Err(err_malformed_jwkec_key());
        };

        Ok(CryptoPublicKey::Ecdsa {
            curve: self.crv.clone(),
            x: BigUint::from_bytes_be(&x_bytes),
            y: BigUint::from_bytes_be(&y_bytes),
        })
    }

    /// DecodePublicKey - decodes JSON Web Key (JWK) as public key
    pub fn decode_public_key(&self) -> Result<CryptoPublicKey> {
        match self.kty.as_str() {
            "RSA" => self.decode_rsa_key(),
            "EC" => self.decode_ec_key(),
            _ if self.alg == "EdDSA" && self.crv == "Ed25519" && !self.x.is_empty() => {
                decode_member(&self.x).map(CryptoPublicKey::Ed25519).ok_or_else(err_malformed_jwkec_key)
            }
            _ => Err(anyhow!("Unknown JWK key type {}", self.kty)),
        }
    }
}
