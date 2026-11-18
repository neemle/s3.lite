//! PORT OF go-src/internal/config/identity/openid/jwks.go (130 lines)
#![warn(unused_must_use)]
use crate::prelude::*;
use base64::Engine;
use num_bigint::BigUint;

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

/// JWKS - https://tools.ietf.org/html/rfc7517
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct JWKS {
    #[serde(rename = "keys", default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<JWKS>,

    #[serde(rename = "kty", default)]
    pub kty: String,
    #[serde(rename = "use", default, skip_serializing_if = "String::is_empty")]
    pub use_: String,
    #[serde(rename = "kid", default, skip_serializing_if = "String::is_empty")]
    pub kid: String,
    #[serde(rename = "alg", default, skip_serializing_if = "String::is_empty")]
    pub alg: String,

    #[serde(rename = "crv", default, skip_serializing_if = "String::is_empty")]
    pub crv: String,
    #[serde(rename = "x", default, skip_serializing_if = "String::is_empty")]
    pub x: String,
    #[serde(rename = "y", default, skip_serializing_if = "String::is_empty")]
    pub y: String,
    #[serde(rename = "d", default, skip_serializing_if = "String::is_empty")]
    pub private_exponent: String,
    #[serde(rename = "n", default, skip_serializing_if = "String::is_empty")]
    pub n: String,
    #[serde(rename = "e", default, skip_serializing_if = "String::is_empty")]
    pub public_exponent: String,
    #[serde(rename = "k", default, skip_serializing_if = "String::is_empty")]
    pub k: String,
}

pub(crate) fn err_malformed_jwkrsa_key() -> Error {
    anyhow!("malformed JWK RSA key")
}
pub(crate) fn err_malformed_jwkec_key() -> Error {
    anyhow!("malformed JWK EC key")
}

impl JWKS {
    fn decode_rsa_key(&self) -> Result<CryptoPublicKey> {
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        if self.n == "" || self.public_exponent == "" {
            return Err(err_malformed_jwkrsa_key());
        }

        // decode exponent
        let ebuf = b64.decode(&self.public_exponent).map_err(|_| err_malformed_jwkrsa_key())?;

        let nbuf = b64.decode(&self.n).map_err(|_| err_malformed_jwkrsa_key())?;

        let n = BigUint::from_bytes_be(&nbuf);
        let exponent_value = BigUint::from_bytes_be(&ebuf);

        use num_traits::ToPrimitive;
        Ok(CryptoPublicKey::Rsa {
            public_exponent: exponent_value.to_i64().unwrap_or(0),
            n: n,
        })
    }

    fn decode_ec_key(&self) -> Result<CryptoPublicKey> {
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        if self.crv == "" || self.x == "" || self.y == "" {
            return Err(err_malformed_jwkec_key());
        }

        let curve: &str = match self.crv.as_str() {
            "P-224" => "P-224",
            "P-256" => "P-256",
            "P-384" => "P-384",
            "P-521" => "P-521",
            _ => return Err(anyhow!("Unknown curve type: {}", self.crv)),
        };

        let xbuf = b64.decode(&self.x).map_err(|_| err_malformed_jwkec_key())?;

        let ybuf = b64.decode(&self.y).map_err(|_| err_malformed_jwkec_key())?;

        let x = BigUint::from_bytes_be(&xbuf);
        let y = BigUint::from_bytes_be(&ybuf);

        Ok(CryptoPublicKey::Ecdsa {
            curve: curve.to_string(),
            x: x,
            y: y,
        })
    }

    /// DecodePublicKey - decodes JSON Web Key (JWK) as public key
    pub fn decode_public_key(&self) -> Result<CryptoPublicKey> {
        match self.kty.as_str() {
            "RSA" => self.decode_rsa_key(),
            "EC" => self.decode_ec_key(),
            _ => {
                if self.alg == "EdDSA" && self.crv == "Ed25519" && self.x != "" {
                    let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD;
                    let pb = b64.decode(&self.x).map_err(|_| err_malformed_jwkec_key())?;
                    return Ok(CryptoPublicKey::Ed25519(pb));
                }
                Err(anyhow!("Unknown JWK key type {}", self.kty))
            }
        }
    }
}
