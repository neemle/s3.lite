use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::constants::{ERR_INVALID_KEY, ERR_INVALID_KEY_TYPE};
use crate::jwt_v4::signing_method::{decode_segment, encode_segment, pkcs1v15_scheme};
use crate::jwt_v4::crypto::crypto;
use crate::jwt_v4::signing_method_2::SigningMethod;
use crate::jwt_v4::public_key::PublicKey;

// ---- RSA ------------------------------------------------------------------------------------

/// SigningMethodRSA implements the RSA family of signing methods (PKCS#1 v1.5).
/// Expects *rsa.PrivateKey for signing and *rsa.PublicKey for validation
#[derive(Debug, Clone)]
pub struct SigningMethodRSA {
    pub name: String,
    pub hash: crypto::Hash,
}

impl SigningMethodRSA {
pub fn alg(&self) -> String {
        self.name.clone()
    }
}

impl SigningMethod for SigningMethodRSA {
    fn verify(&self, signing_string: &str, signature: &str, key: &dyn Any) -> Result<()> {
        let signal = decode_segment(signature)?;
        let pubkey: rsa::RsaPublicKey = if let Some(k) = key.downcast_ref::<rsa::RsaPublicKey>() {
            k.clone()
        } else if let Some(PublicKey::Rsa(k)) = key.downcast_ref::<PublicKey>() {
            k.clone()
        } else if let Some(k) = key.downcast_ref::<rsa::RsaPrivateKey>() {
            rsa::RsaPublicKey::from(k)
        } else {
            return Err(anyhow::Error::new(ERR_INVALID_KEY_TYPE));
        };
        // Verify the signature
        // golang-jwt v4 returns rsa.VerifyPKCS1v15's error as is
        pubkey
            .verify(pkcs1v15_scheme(self.hash), &self.hash.sum(signing_string.as_bytes()), &signal)
            .map_err(|_| anyhow!("crypto/rsa: verification error"))
    }

    fn sign(&self, signing_string: &str, key: &dyn Any) -> Result<String> {
        let Some(privkey) = key.downcast_ref::<rsa::RsaPrivateKey>() else {
            return Err(anyhow::Error::new(ERR_INVALID_KEY));
        };
        let hashed = self.hash.sum(signing_string.as_bytes());
        let sig_bytes = privkey.sign(pkcs1v15_scheme(self.hash), &hashed).map_err(|error| anyhow!("{}", error))?;
        Ok(encode_segment(&sig_bytes))
    }

    fn alg(&self) -> String {
        self.name.clone()
    }

    fn clone_arc(&self) -> Arc<dyn SigningMethod> {
        Arc::new(self.clone())
    }
}
