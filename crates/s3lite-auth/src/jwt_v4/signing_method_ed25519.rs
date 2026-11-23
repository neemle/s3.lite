use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::constants::{ERR_ED25519_VERIFICATION, ERR_INVALID_KEY_TYPE};
use crate::jwt_v4::signing_method::{decode_segment, encode_segment};
use crate::jwt_v4::signing_method_2::SigningMethod;
use crate::jwt_v4::public_key::PublicKey;

/// SigningMethodEd25519 implements the EdDSA signing method.
/// Expects ed25519.PrivateKey for signing and ed25519.PublicKey for verification
#[derive(Debug, Clone)]
pub(crate) struct SigningMethodEd25519;

impl SigningMethod for SigningMethodEd25519 {
    fn verify(&self, signing_string: &str, signature: &str, key: &dyn Any) -> Result<()> {
        let pk: Vec<u8> = if let Some(k) = key.downcast_ref::<ed25519_dalek::VerifyingKey>() {
            k.to_bytes().to_vec()
        } else if let Some(PublicKey::Ed25519(k)) = key.downcast_ref::<PublicKey>() {
            k.clone()
        } else {
            return Err(anyhow::Error::new(ERR_INVALID_KEY_TYPE));
        };
        // Decode the signature
        let signal = decode_segment(signature)?;
        // Verify the signature
        let ok = (|| -> Option<()> {
            let pk: [u8; 32] = pk.as_slice().try_into().ok()?;
            let vk = ed25519_dalek::VerifyingKey::from_bytes(&pk).ok()?;
            let signal: [u8; 64] = signal.as_slice().try_into().ok()?;
            vk.verify_strict(signing_string.as_bytes(), &ed25519_dalek::Signature::from_bytes(&signal)).ok()
        })();
        match ok {
            Some(()) => Ok(()),
            None => Err(anyhow::Error::new(ERR_ED25519_VERIFICATION)),
        }
    }

    fn sign(&self, signing_string: &str, key: &dyn Any) -> Result<String> {
        use ed25519_dalek::Signer;
        let Some(sk) = key.downcast_ref::<ed25519_dalek::SigningKey>() else {
            return Err(anyhow::Error::new(ERR_INVALID_KEY_TYPE));
        };
        Ok(encode_segment(&sk.sign(signing_string.as_bytes()).to_bytes()))
    }

    fn alg(&self) -> String {
        "EdDSA".to_string()
    }

    fn clone_arc(&self) -> Arc<dyn SigningMethod> {
        Arc::new(self.clone())
    }
}
