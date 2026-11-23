use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::jwt_error::JwtError;
use crate::jwt_v4::crypto::crypto;
use crate::jwt_v4::signing_method_2::SigningMethod;
use crate::jwt_v4::signing_method_fn::SigningMethodFn;
use crate::jwt_v4::signing_method_hmac::SigningMethodHMAC;
use crate::jwt_v4::signing_method_rsa::SigningMethodRSA;
use crate::jwt_v4::signing_method_ecdsa::SigningMethodECDSA;
use crate::jwt_v4::signing_method_ed25519::SigningMethodEd25519;

// ---------------------------------------------------------------------------------------------
// Errors

pub const VALIDATION_ERROR_MALFORMED: u32 = 1 << 0;

// Token is malformed
pub const VALIDATION_ERROR_UNVERIFIABLE: u32 = 1 << 1;

// Token could not be verified because of signing problems
pub const VALIDATION_ERROR_SIGNATURE_INVALID: u32 = 1 << 2;

// Signature validation failed

// Standard Claim validation errors
pub const VALIDATION_ERROR_AUDIENCE: u32 = 1 << 3;

// AUD validation failed
pub const VALIDATION_ERROR_EXPIRED: u32 = 1 << 4;

// EXP validation failed
pub const VALIDATION_ERROR_ISSUED_AT: u32 = 1 << 5;

// IAT validation failed
pub const VALIDATION_ERROR_ISSUER: u32 = 1 << 6;

// ISS validation failed
pub const VALIDATION_ERROR_NOT_VALID_YET: u32 = 1 << 7;

// NBF validation failed
pub const VALIDATION_ERROR_ID: u32 = 1 << 8;

// JTI validation failed
pub const VALIDATION_ERROR_CLAIMS_INVALID: u32 = 1 << 9;

pub(crate) const ERR_INVALID_KEY: JwtError = JwtError("key is invalid");

pub(crate) const ERR_INVALID_KEY_TYPE: JwtError = JwtError("key is of invalid type");

pub(crate) const ERR_HASH_UNAVAILABLE: JwtError = JwtError("the requested hash function is unavailable");

pub(crate) const ERR_SIGNATURE_INVALID: JwtError = JwtError("signature is invalid");

pub(crate) const ERR_ECDSA_VERIFICATION: JwtError = JwtError("crypto/ecdsa: verification error");

pub(super) static SIGNING_METHODS: LazyLock<parking_lot::RwLock<HashMap<String, SigningMethodFn>>> = LazyLock::new(|| {
    let mut methods: HashMap<String, SigningMethodFn> = HashMap::new();
    for (name, hash) in [
        ("HS256", crypto::SHA256),
        ("HS384", crypto::SHA384),
        ("HS512", crypto::SHA512),
    ] {
        methods.insert(
            name.to_string(),
            Box::new(move || {
                Arc::new(SigningMethodHMAC {
                    name: name.to_string(),
                    hash: hash,
                }) as Arc<dyn SigningMethod>
            }),
        );
    }
    for (name, hash) in [
        ("RS256", crypto::SHA256),
        ("RS384", crypto::SHA384),
        ("RS512", crypto::SHA512),
    ] {
        methods.insert(
            name.to_string(),
            Box::new(move || {
                Arc::new(SigningMethodRSA {
                    name: name.to_string(),
                    hash: hash,
                }) as Arc<dyn SigningMethod>
            }),
        );
    }
    for (name, hash, ks, cb) in [
        ("ES256", crypto::SHA256, 32usize, 256usize),
        ("ES384", crypto::SHA384, 48, 384),
        ("ES512", crypto::SHA512, 66, 521),
    ] {
        methods.insert(
            name.to_string(),
            Box::new(move || {
                Arc::new(SigningMethodECDSA {
                    name: name.to_string(),
                    hash: hash,
                    key_size: ks,
                    curve_bits: cb,
                }) as Arc<dyn SigningMethod>
            }),
        );
    }
    methods.insert("EdDSA".to_string(), Box::new(|| Arc::new(SigningMethodEd25519) as Arc<dyn SigningMethod>));
    parking_lot::RwLock::new(methods)
});

pub(super) const DIGEST_INFO_SHA256: [u8; 19] = [
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x01, 0x05, 0x00, 0x04, 0x20,
];

pub(super) const DIGEST_INFO_SHA384: [u8; 19] = [
    0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02, 0x05, 0x00, 0x04, 0x30,
];

pub(super) const DIGEST_INFO_SHA3_256: [u8; 19] = [
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x08, 0x05, 0x00, 0x04, 0x20,
];

pub(super) const DIGEST_INFO_SHA3_384: [u8; 19] = [
    0x30, 0x41, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x09, 0x05, 0x00, 0x04, 0x30,
];

pub(super) const DIGEST_INFO_SHA3_512: [u8; 19] = [
    0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x0a, 0x05, 0x00, 0x04, 0x40,
];

pub(super) const DIGEST_INFO_SHA512: [u8; 19] = [
    0x30, 0x51, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03, 0x05, 0x00, 0x04, 0x40,
];

// ---- EdDSA ----------------------------------------------------------------------------------

/// ErrEd25519Verification (Go: ed25519: verification error)
pub(crate) const ERR_ED25519_VERIFICATION: JwtError = JwtError("ed25519: verification error");
