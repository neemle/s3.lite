use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::constants::{ERR_INVALID_KEY_TYPE, ERR_SIGNATURE_INVALID};
use crate::jwt_v4::signing_method::{decode_segment, encode_segment, hmac_key, hmac_sum};
use crate::jwt_v4::crypto::crypto;
use crate::jwt_v4::signing_method_2::SigningMethod;

// ---- HMAC -----------------------------------------------------------------------------------

/// SigningMethodHMAC implements the HMAC-SHA family of signing methods.
/// Expects key type of []byte for both signing and validation
#[derive(Debug, Clone)]
pub struct SigningMethodHMAC {
    pub name: String,
    pub hash: crypto::Hash,
}

impl SigningMethodHMAC {
pub fn alg(&self) -> String {
        self.name.clone()
    }
}

impl SigningMethod for SigningMethodHMAC {
    fn verify(&self, signing_string: &str, signature: &str, key: &dyn Any) -> Result<()> {
        let Some(key_bytes) = hmac_key(key) else {
            return Err(anyhow::Error::new(ERR_INVALID_KEY_TYPE));
        };
        // Decode signature, for comparison
        let signal = decode_segment(signature)?;
        let expected = hmac_sum(self.hash, key_bytes, signing_string.as_bytes())?;
        use subtle::ConstantTimeEq;
        if signal.len() == expected.len() && bool::from(signal.ct_eq(&expected)) {
            Ok(())
        } else {
            Err(anyhow::Error::new(ERR_SIGNATURE_INVALID))
        }
    }

    fn sign(&self, signing_string: &str, key: &dyn Any) -> Result<String> {
        let Some(key_bytes) = hmac_key(key) else {
            return Err(anyhow::Error::new(ERR_INVALID_KEY_TYPE));
        };
        let sum = hmac_sum(self.hash, key_bytes, signing_string.as_bytes())?;
        Ok(encode_segment(&sum))
    }

    fn alg(&self) -> String {
        self.name.clone()
    }

    fn clone_arc(&self) -> Arc<dyn SigningMethod> {
        Arc::new(self.clone())
    }
}
