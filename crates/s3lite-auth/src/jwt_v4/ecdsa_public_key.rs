use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::signing_method::{padded_rs, strip_leading_zeros};

// ---- Public key container -------------------------------------------------------------------

/// ECDSA public key (Go: *ecdsa.PublicKey) on one of the curves golang-jwt can verify.
#[derive(Clone)]
pub enum EcdsaPublicKey {
    P256(p256::ecdsa::VerifyingKey),
    P384(p384::ecdsa::VerifyingKey),
    P521(p521::ecdsa::VerifyingKey),
    /// A key whose point is not on the curve or whose curve is not supported (P-224): every
    /// verification fails like Go's ecdsa.Verify returning false.
    Invalid,
}

impl std::fmt::Debug for EcdsaPublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let curve = match self {
            EcdsaPublicKey::P256(_) => "P-256",
            EcdsaPublicKey::P384(_) => "P-384",
            EcdsaPublicKey::P521(_) => "P-521",
            EcdsaPublicKey::Invalid => "invalid",
        };
        write!(f, "EcdsaPublicKey({})", curve)
    }
}

impl EcdsaPublicKey {
/// FromXY builds the key of the named curve (JWK `crv`) from affine X/Y (big-endian, any length).
    pub fn from_xy(curve: &str, x: &[u8], y: &[u8]) -> EcdsaPublicKey {
        let fs = match curve {
            "P-256" => 32,
            "P-384" => 48,
            "P-521" => 66,
            _ => return EcdsaPublicKey::Invalid,
        };
        let (x, y) = (strip_leading_zeros(x), strip_leading_zeros(y));
        if x.len() > fs || y.len() > fs {
            return EcdsaPublicKey::Invalid;
        }
        let mut pt = vec![0u8; 1 + 2 * fs];
        pt[0] = 4;
        pt[1 + fs - x.len()..1 + fs].copy_from_slice(x);
        pt[1 + 2 * fs - y.len()..].copy_from_slice(y);
        let key = match curve {
            "P-256" => p256::ecdsa::VerifyingKey::from_sec1_bytes(&pt).map(EcdsaPublicKey::P256).ok(),
            "P-384" => p384::ecdsa::VerifyingKey::from_sec1_bytes(&pt).map(EcdsaPublicKey::P384).ok(),
            _ => p521::ecdsa::VerifyingKey::from_sec1_bytes(&pt).map(EcdsaPublicKey::P521).ok(),
        };
        key.unwrap_or(EcdsaPublicKey::Invalid)
    }

fn field_size(&self) -> usize {
        match self {
            EcdsaPublicKey::P256(_) => 32,
            EcdsaPublicKey::P384(_) => 48,
            EcdsaPublicKey::P521(_) => 66,
            EcdsaPublicKey::Invalid => 0,
        }
    }

/// verify_prehash checks (r, s) over an already hashed message like Go's ecdsa.Verify; false on any failure
    /// (an invalid key, or an r or s that does not fit the curve).
    pub(super) fn verify_prehash(&self, hashed: &[u8], r_component: &[u8], s_component: &[u8]) -> bool {
        use p256::ecdsa::signature::hazmat::PrehashVerifier;
        match (self, padded_rs(r_component, s_component, self.field_size())) {
            (EcdsaPublicKey::P256(k), Some(raw)) => {
                p256::ecdsa::Signature::from_slice(&raw).is_ok_and(|signal| k.verify_prehash(hashed, &signal).is_ok())
            }
            (EcdsaPublicKey::P384(k), Some(raw)) => {
                p384::ecdsa::Signature::from_slice(&raw).is_ok_and(|signal| k.verify_prehash(hashed, &signal).is_ok())
            }
            (EcdsaPublicKey::P521(k), Some(raw)) => {
                p521::ecdsa::Signature::from_slice(&raw).is_ok_and(|signal| k.verify_prehash(hashed, &signal).is_ok())
            }
            _ => false,
        }
    }
}
