//! Stand-in for github.com/golang-jwt/jwt/v4.
//!
//! HS256/384/512 and RS256/384/512 (real, via hmac/sha2/rsa); ES* (ECDSA), PS* and SHA3 based variants are typed
//! stubs that return an error (TODO(port): needs p256/p384/sha3 crates). Keys travel as `&dyn Any`:
//! HMAC accepts `Vec<u8>`, `String`, `Box<[u8]>`; RSA accepts `rsa::RsaPublicKey` / `rsa::RsaPrivateKey`.
//! Callers may use `IntoKey` (implemented for `&[u8]`, `&str`, `Vec<u8>`, ...) when signing.

#![warn(unused_must_use)]

mod constants;
mod jwt_error;
mod validation_error;
mod signing_method;
pub mod crypto;
mod into_key;
mod signing_method_2;
mod signing_method_fn;
mod signing_method_hmac;
mod signing_method_rsa;
mod ecdsa_public_key;
mod ecdsa_private_key;
mod public_key;
mod signing_method_ecdsa;
mod signing_method_ed25519;
mod claims;
mod map_claims;
mod map_claims_ext;
mod token;
mod parser;

pub use constants::{
    VALIDATION_ERROR_AUDIENCE, VALIDATION_ERROR_CLAIMS_INVALID, VALIDATION_ERROR_EXPIRED,
    VALIDATION_ERROR_ID, VALIDATION_ERROR_ISSUED_AT, VALIDATION_ERROR_ISSUER,
    VALIDATION_ERROR_MALFORMED, VALIDATION_ERROR_NOT_VALID_YET,
    VALIDATION_ERROR_SIGNATURE_INVALID, VALIDATION_ERROR_UNVERIFIABLE,
};
pub(crate) use constants::{
    ERR_ECDSA_VERIFICATION, ERR_ED25519_VERIFICATION, ERR_HASH_UNAVAILABLE, ERR_INVALID_KEY,
    ERR_INVALID_KEY_TYPE, ERR_SIGNATURE_INVALID,
};
pub(crate) use jwt_error::JwtError;
pub use validation_error::ValidationError;
pub use signing_method::{
    decode_segment, encode_segment, get_signing_method, new, new_validation_error,
    new_with_claims, register_signing_method,
};
pub use into_key::IntoKey;
pub use signing_method_2::SigningMethod;
pub use signing_method_hmac::SigningMethodHMAC;
pub use signing_method_rsa::SigningMethodRSA;
pub use ecdsa_public_key::EcdsaPublicKey;
pub use ecdsa_private_key::EcdsaPrivateKey;
pub use public_key::PublicKey;
pub use signing_method_ecdsa::SigningMethodECDSA;
pub(crate) use signing_method_ed25519::SigningMethodEd25519;
pub use claims::Claims;
pub use map_claims::MapClaims;
pub use map_claims_ext::MapClaimsExt;
pub use token::Token;
pub use parser::Parser;

use constants::{DIGEST_INFO_SHA256, DIGEST_INFO_SHA384, DIGEST_INFO_SHA3_256, DIGEST_INFO_SHA3_384, DIGEST_INFO_SHA3_512, DIGEST_INFO_SHA512, SIGNING_METHODS};
use signing_method::{hmac_key, hmac_sum, lookup_key, malformed, new_with_claims_json, now_unix, number_of, padded_rs, parse_header_segment, pkcs1v15_scheme, refuse_short_digest, signature_error, signing_method_of, strip_leading_zeros, v_err, validate_claims};
use signing_method_fn::{SigningMethodFn};
