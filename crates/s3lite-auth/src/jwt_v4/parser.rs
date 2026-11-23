use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::constants::{VALIDATION_ERROR_MALFORMED, VALIDATION_ERROR_SIGNATURE_INVALID};
use crate::jwt_v4::signing_method::{decode_segment, lookup_key, malformed, parse_header_segment, signature_error, signing_method_of, v_err, validate_claims};
use crate::jwt_v4::signing_method_2::SigningMethod;
use crate::jwt_v4::claims::Claims;
use crate::jwt_v4::token::Token;

// ---------------------------------------------------------------------------------------------
// Parser

/// Parser is the token parser (Go: jwt.Parser).
#[derive(Debug, Clone, Default)]
pub struct Parser {
    // If populated, only these methods will be considered valid.
    pub valid_methods: Vec<String>,
}

impl Parser {
/// ParseWithClaims parses, validates, and verifies like Parse, but supplies a default object
    /// implementing the Claims interface. The claims are decoded into `claims`.
    pub fn parse_with_claims<C: Claims + ?Sized, K: Any, F: Fn(&Token) -> Result<K>>(
        &self,
        token_string: &str,
        claims: &mut C,
        key_func: F,
    ) -> Result<Token> {
        let (mut token, parts) = self.parse_unverified(token_string, claims)?;
        self.check_valid_method(token.method.as_ref())?;
        let key = lookup_key(&token, key_func)?;

        // Validate Claims
        let mut v_err_out = validate_claims(claims);

        // Perform validation
        token.signature = parts[2].clone();
        if let Some(err) = signature_error(&token, &parts, &key) {
            v_err_out.inner = Some(err);
            v_err_out.errors |= VALIDATION_ERROR_SIGNATURE_INVALID;
        }

        if v_err_out.valid() {
            token.valid = true;
            return Ok(token);
        }

        Err(anyhow::Error::new(v_err_out))
    }

/// check_valid_method - the token's signing method must be one of the required set (when configured).
    fn check_valid_method(&self, method: &dyn SigningMethod) -> Result<()> {
        if self.valid_methods.is_empty() {
            return Ok(());
        }
        let alg = method.alg();
        if self.valid_methods.contains(&alg) {
            return Ok(());
        }
        Err(v_err(
            &format!("signing method {} is invalid", alg),
            VALIDATION_ERROR_SIGNATURE_INVALID,
        ))
    }

/// ParseUnverified parses the token but doesn't validate the signature.
    ///
    /// WARNING: Don't use this method unless you know what you're doing.
    pub fn parse_unverified<C: Claims + ?Sized>(
        &self,
        token_string: &str,
        claims: &mut C,
    ) -> Result<(Token, Vec<String>)> {
        let parts: Vec<String> = token_string.split('.').map(std::string::ToString::to_string).collect();
        if parts.len() != 3 {
            return Err(v_err(
                "token contains an invalid number of segments",
                VALIDATION_ERROR_MALFORMED,
            ));
        }

        // parse Header
        let header = parse_header_segment(token_string, &parts[0])?;

        // parse Claims
        let claim_bytes = decode_segment(&parts[1]).map_err(malformed)?;
        claims.from_json(&claim_bytes).map_err(malformed)?;

        // Lookup signature method
        let method = signing_method_of(&header)?;

        let token = Token {
            raw: token_string.to_string(),
            method,
            header,
            claims: serde_json::from_slice(&claim_bytes).unwrap_or(Value::Null),
            signature: String::new(),
            valid: false,
            claims_json: claim_bytes,
        };

        Ok((token, parts))
    }
}
