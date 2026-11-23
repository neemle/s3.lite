use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::constants::{DIGEST_INFO_SHA256, DIGEST_INFO_SHA384, DIGEST_INFO_SHA3_256, DIGEST_INFO_SHA3_384, DIGEST_INFO_SHA3_512, DIGEST_INFO_SHA512, ERR_HASH_UNAVAILABLE, SIGNING_METHODS, VALIDATION_ERROR_CLAIMS_INVALID, VALIDATION_ERROR_MALFORMED, VALIDATION_ERROR_UNVERIFIABLE};
use crate::jwt_v4::validation_error::ValidationError;
use crate::jwt_v4::crypto::crypto;
use crate::jwt_v4::signing_method_2::SigningMethod;
use crate::jwt_v4::signing_method_fn::SigningMethodFn;
use crate::jwt_v4::ecdsa_private_key::EcdsaPrivateKey;
use crate::jwt_v4::claims::Claims;
use crate::jwt_v4::token::Token;

/// NewValidationError is a helper for constructing a ValidationError with a string error message
pub fn new_validation_error(error_text: &str, error_flags: u32) -> ValidationError {
    ValidationError {
        inner: None,
        errors: error_flags,
        text: error_text.to_string(),
    }
}

pub(super) fn v_err(text: &str, flags: u32) -> anyhow::Error {
    anyhow::Error::new(new_validation_error(text, flags))
}

pub(super) fn hmac_key(key: &dyn Any) -> Option<&[u8]> {
    if let Some(k) = key.downcast_ref::<Vec<u8>>() {
        return Some(k.as_slice());
    }
    if let Some(k) = key.downcast_ref::<String>() {
        return Some(k.as_bytes());
    }
    if let Some(k) = key.downcast_ref::<Box<[u8]>>() {
        return Some(&k[..]);
    }
    if let Some(k) = key.downcast_ref::<&'static [u8]>() {
        return Some(*k);
    }
    None
}

/// RegisterSigningMethod registers the "alg" name and a factory function for signing method.
/// This is typically done during init() in the method's implementation
pub fn register_signing_method(alg: &str, f: SigningMethodFn) {
    SIGNING_METHODS.write().insert(alg.to_string(), f);
}

/// GetSigningMethod retrieves a signing method from an "alg" string
pub fn get_signing_method(alg: &str) -> Option<Arc<dyn SigningMethod>> {
    SIGNING_METHODS.read().get(alg).map(|f| f())
}

/// mac_of - the HMAC of `data` under `key` with the MAC type `M` (HMAC takes keys of any length).
fn mac_of<M: hmac::Mac + hmac::digest::KeyInit>(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = crate::mac::keyed_mac::<M>(key);
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

pub(super) fn hmac_sum(hash: crypto::Hash, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    use hmac::Hmac;
    match hash {
        crypto::SHA256 => Ok(mac_of::<Hmac<sha2::Sha256>>(key, data)),
        crypto::SHA384 => Ok(mac_of::<Hmac<sha2::Sha384>>(key, data)),
        crypto::SHA512 => Ok(mac_of::<Hmac<sha2::Sha512>>(key, data)),
        _ => Err(anyhow::Error::new(ERR_HASH_UNAVAILABLE)),
    }
}

/// refuse_short_digest - RustCrypto ecdsa 0.17 pads short digests; a signature is still refused below half the field size.
pub(super) fn refuse_short_digest(key: &EcdsaPrivateKey, hashed: &[u8]) -> Result<()> {
    let min_digest = match key {
        EcdsaPrivateKey::P256(_) => 16,
        EcdsaPrivateKey::P384(_) => 24,
        EcdsaPrivateKey::P521(_) => 33,
    };
    if hashed.len() < min_digest {
        return Err(anyhow!("ecdsa: the {} byte digest is shorter than half the field size", hashed.len()));
    }
    Ok(())
}

/// pkcs1v15_scheme - the PKCS#1 v1.5 signature scheme of a hash: its DER encoded DigestInfo prefix and digest length.
pub(super) fn pkcs1v15_scheme(hash: crypto::Hash) -> rsa::Pkcs1v15Sign {
    // DER encoded DigestInfo prefixes (RFC 8017, section 9.2 note 1)
    let (prefix, len): (&[u8], usize) = match hash {
        crypto::Hash::Sha256 => (&DIGEST_INFO_SHA256, 32),
        crypto::Hash::Sha384 => (&DIGEST_INFO_SHA384, 48),
        crypto::Hash::Sha512 => (&DIGEST_INFO_SHA512, 64),
        crypto::Hash::Sha3_256 => (&DIGEST_INFO_SHA3_256, 32),
        crypto::Hash::Sha3_384 => (&DIGEST_INFO_SHA3_384, 48),
        crypto::Hash::Sha3_512 => (&DIGEST_INFO_SHA3_512, 64),
    };
    rsa::Pkcs1v15Sign { hash_len: Some(len), prefix: prefix.to_vec().into_boxed_slice() }
}

pub(super) fn strip_leading_zeros(bytes: &[u8]) -> &[u8] {
    let i = bytes.iter().position(|byte| *byte != 0).unwrap_or(bytes.len());
    &bytes[i..]
}

/// padded_rs - `r || s` with both integers left padded to `fs` bytes; None when either does not fit (r or s >= N).
pub(super) fn padded_rs(r_component: &[u8], s_component: &[u8], fs: usize) -> Option<Vec<u8>> {
    let (r_component, s_component) = (strip_leading_zeros(r_component), strip_leading_zeros(s_component));
    if r_component.len() > fs || s_component.len() > fs {
        return None;
    }
    let mut raw = vec![0u8; 2 * fs];
    raw[fs - r_component.len()..fs].copy_from_slice(r_component);
    raw[2 * fs - s_component.len()..].copy_from_slice(s_component);
    Some(raw)
}

// ---------------------------------------------------------------------------------------------
// Base64 segments

/// EncodeSegment encodes a JWT specific base64url encoding with padding stripped
pub fn encode_segment(seg: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(seg)
}

/// DecodeSegment decodes a JWT specific base64url encoding with padding stripped
pub fn decode_segment(seg: &str) -> Result<Vec<u8>> {
    let seg = seg.trim_end_matches('=');
    Ok(base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(seg.as_bytes())?)
}

pub(super) fn now_unix() -> i64 {
    Timestamp::now().timestamp()
}

pub(super) fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(text) => text.parse::<f64>().ok(),
        _ => None,
    }
}

/// New creates a new Token with the specified signing method and an empty map of claims.
pub fn new(method: &dyn SigningMethod) -> Token {
    new_with_claims_json(method, b"{}".to_vec())
}

/// NewWithClaims creates a new Token with the specified signing method and claims.
pub fn new_with_claims(method: &dyn SigningMethod, claims: &dyn Claims) -> Token {
    let js = claims.to_json().unwrap_or_else(|_| b"{}".to_vec());
    new_with_claims_json(method, js)
}

pub(super) fn new_with_claims_json(method: &dyn SigningMethod, claims_json: Vec<u8>) -> Token {
    // Go marshals header maps with sorted keys.
    let mut header = Map::new();
    header.insert("alg".to_string(), Value::String(method.alg()));
    header.insert("typ".to_string(), Value::String("JWT".to_string()));
    Token {
        raw: String::new(),
        method: method.clone_arc(),
        header,
        claims: serde_json::from_slice(&claims_json).unwrap_or(Value::Null),
        signature: String::new(),
        valid: false,
        claims_json,
    }
}

/// signature_error - why the token's signature does not verify with `key`; None when it does.
pub(super) fn signature_error(token: &Token, parts: &[String], key: &dyn Any) -> Option<anyhow::Error> {
    let signing_string = format!("{}.{}", parts[0], parts[1]);
    token.method.verify(&signing_string, &token.signature, key).err()
}

/// malformed - wraps a decoding error into a "malformed" validation error.
pub(super) fn malformed(error: anyhow::Error) -> anyhow::Error {
    anyhow::Error::new(ValidationError {
        inner: Some(error),
        errors: VALIDATION_ERROR_MALFORMED,
        text: String::new(),
    })
}

/// parse_header_segment - decodes the base64 JSON header segment of a token.
pub(super) fn parse_header_segment(token_string: &str, segment: &str) -> Result<Map<String, Value>> {
    let header_bytes = match decode_segment(segment) {
        Ok(bytes) => bytes,
        Err(_) if token_string.starts_with("Bearer ") => {
            return Err(v_err(
                "tokenstring should not contain 'bearer '",
                VALIDATION_ERROR_MALFORMED,
            ));
        }
        Err(error) => return Err(malformed(error)),
    };
    serde_json::from_slice(&header_bytes).map_err(|error| malformed(error.into()))
}

/// signing_method_of - the signing method named by the header's "alg" member.
pub(super) fn signing_method_of(header: &Map<String, Value>) -> Result<Arc<dyn SigningMethod>> {
    match header.get("alg") {
        Some(Value::String(alg)) => get_signing_method(alg)
            .ok_or_else(|| v_err("signing method (alg) is unavailable.", VALIDATION_ERROR_UNVERIFIABLE)),
        _ => Err(v_err(
            "signing method (alg) is unspecified.",
            VALIDATION_ERROR_UNVERIFIABLE,
        )),
    }
}

/// lookup_key - asks `keyFunc` for the verification key; any non-validation error becomes "unverifiable".
pub(super) fn lookup_key<K: Any, F: Fn(&Token) -> Result<K>>(token: &Token, key_func: F) -> Result<K> {
    key_func(token).map_err(|error| {
        // keyFunc returned an error
        if error.downcast_ref::<ValidationError>().is_some() {
            return error;
        }
        anyhow::Error::new(ValidationError {
            inner: Some(error),
            errors: VALIDATION_ERROR_UNVERIFIABLE,
            text: String::new(),
        })
    })
}

/// validate_claims - the validation error for the claims' own Valid(); a plain error is flagged as "claims invalid".
pub(super) fn validate_claims<C: Claims + ?Sized>(claims: &C) -> ValidationError {
    let Err(error) = claims.valid() else {
        return ValidationError::default();
    };
    // If the Claims Valid returned an error, check if it is a validation error,
    // If it was another error type, create a ValidationError with a generic ClaimsInvalid flag set
    match error.downcast::<ValidationError>() {
        Ok(validation_error) => validation_error,
        Err(error) => ValidationError {
            inner: Some(error),
            errors: VALIDATION_ERROR_CLAIMS_INVALID,
            text: String::new(),
        },
    }
}
