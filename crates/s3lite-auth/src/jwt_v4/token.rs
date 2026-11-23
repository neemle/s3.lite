use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::signing_method::encode_segment;
use crate::jwt_v4::into_key::IntoKey;
use crate::jwt_v4::signing_method_2::SigningMethod;

// ---------------------------------------------------------------------------------------------
// Token

/// Token represents a JWT Token. Different fields will be used depending on whether you're creating or
/// parsing/verifying a token.
#[derive(Clone)]
pub struct Token {
    pub raw: String,                            // The raw token.  Populated when you Parse a token
    pub method: Arc<dyn SigningMethod>,         // The signing method used or to be used
    pub header: Map<String, Value>,             // The first segment of the token
    pub claims: Value,                          // JSON copy of the second segment of the token
    pub signature: String,                      // The third segment of the token.  Populated when you Parse a token
    pub valid: bool,                            // Is the token valid?  Populated when you Parse/Verify a token
    pub(super) claims_json: Vec<u8>,
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Token")
            .field("Raw", &self.raw)
            .field("Valid", &self.valid)
            .finish()
    }
}

impl Token {
/// SignedString gets the complete, signed token.
    pub fn signed_string<K: IntoKey>(&self, key: K) -> Result<String> {
        self.signed_string_with_key(&*key.into_key())
    }

// The part of `signed_string` that does not depend on the spelling of the key.
    fn signed_string_with_key(&self, key: &dyn Any) -> Result<String> {
        let sstr = self.signing_string();
        let signal = self.method.sign(&sstr, key)?;
        Ok(format!("{}.{}", sstr, signal))
    }

/// SigningString generates the signing string. This is the most expensive part of the whole deal.
    /// Unless you need this for something special, just go straight for SignedString.
    pub fn signing_string(&self) -> String {
        // a JSON value always serializes
        let header_json = Value::Object(self.header.clone()).to_string();
        let claims_bytes = if self.claims_json.is_empty() { self.claims.to_string().into_bytes() } else { self.claims_json.clone() };
        format!("{}.{}", encode_segment(header_json.as_bytes()), encode_segment(&claims_bytes))
    }
}
