use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::constants::{ERR_ECDSA_VERIFICATION, ERR_INVALID_KEY, ERR_INVALID_KEY_TYPE};
use crate::jwt_v4::signing_method::{decode_segment, encode_segment, refuse_short_digest};
use crate::jwt_v4::crypto::crypto;
use crate::jwt_v4::signing_method_2::SigningMethod;
use crate::jwt_v4::ecdsa_public_key::EcdsaPublicKey;
use crate::jwt_v4::ecdsa_private_key::EcdsaPrivateKey;
use crate::jwt_v4::public_key::PublicKey;

// ---- ECDSA ----------------------------------------------------------------------------------

/// SigningMethodECDSA implements the ECDSA family of signing methods.
/// Expects *ecdsa.PrivateKey for signing and *ecdsa.PublicKey for verification
#[derive(Debug, Clone)]
pub struct SigningMethodECDSA {
    pub name: String,
    pub hash: crypto::Hash,
    pub key_size: usize,
    pub curve_bits: usize,
}

impl SigningMethodECDSA {
pub fn alg(&self) -> String {
        self.name.clone()
    }
}

impl SigningMethod for SigningMethodECDSA {
    fn verify(&self, signing_string: &str, signature: &str, key: &dyn Any) -> Result<()> {
        // Decode the signature
        let signal = decode_segment(signature)?;
        // Get the key
        let ecdsa_key: &EcdsaPublicKey = if let Some(k) = key.downcast_ref::<EcdsaPublicKey>() {
            k
        } else if let Some(PublicKey::Ecdsa(k)) = key.downcast_ref::<PublicKey>() {
            k
        } else {
            return Err(anyhow::Error::new(ERR_INVALID_KEY_TYPE));
        };
        if signal.len() != 2 * self.key_size {
            return Err(anyhow::Error::new(ERR_ECDSA_VERIFICATION));
        }
        let (r_component, s_component) = signal.split_at(self.key_size);
        // Create hasher
        let hashed = self.hash.sum(signing_string.as_bytes());
        // Verify the signature
        if ecdsa_key.verify_prehash(&hashed, r_component, s_component) {
            Ok(())
        } else {
            Err(anyhow::Error::new(ERR_ECDSA_VERIFICATION))
        }
    }

    fn sign(&self, signing_string: &str, key: &dyn Any) -> Result<String> {
        use p256::ecdsa::signature::hazmat::PrehashSigner;
        let Some(ecdsa_key) = key.downcast_ref::<EcdsaPrivateKey>() else {
            return Err(anyhow::Error::new(ERR_INVALID_KEY_TYPE));
        };
        let hashed = self.hash.sum(signing_string.as_bytes());
        refuse_short_digest(ecdsa_key, &hashed)?;
        // r || s, each left padded to the curve size (the curve must match the method, like Go's CurveBits check). A digest that
        // is long enough always signs; if signing failed nonetheless the signature is empty and the length check below refuses it.
        let raw: Vec<u8> = match ecdsa_key {
            EcdsaPrivateKey::P256(k) => {
                k.sign_prehash(&hashed).map(|signal: p256::ecdsa::Signature| signal.to_bytes().to_vec()).unwrap_or_default()
            }
            EcdsaPrivateKey::P384(k) => {
                k.sign_prehash(&hashed).map(|signal: p384::ecdsa::Signature| signal.to_bytes().to_vec()).unwrap_or_default()
            }
            EcdsaPrivateKey::P521(k) => {
                k.sign_prehash(&hashed).map(|signal: p521::ecdsa::Signature| signal.to_bytes().to_vec()).unwrap_or_default()
            }
        };
        if raw.len() != 2 * self.key_size {
            return Err(anyhow::Error::new(ERR_INVALID_KEY));
        }
        Ok(encode_segment(&raw))
    }

    fn alg(&self) -> String {
        self.name.clone()
    }

    fn clone_arc(&self) -> Arc<dyn SigningMethod> {
        Arc::new(self.clone())
    }
}
