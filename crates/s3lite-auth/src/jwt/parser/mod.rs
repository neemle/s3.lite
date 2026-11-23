//! PORT OF go-src/internal/jwt/parser.go (526 lines)

#![warn(unused_must_use)]

pub mod jwtgo;
pub mod jsonparser;
mod crypto_hash;
mod signing_method_hmac;
mod constants;
mod claims_token;
mod parse_unverified;
mod standard_claims;
mod map_claims;

pub(crate) use crypto_hash::CryptoHash;
pub use signing_method_hmac::SigningMethodHMAC;
pub use constants::{BASE64_BUFFER_SIZE, BASE64_BUF_POOL, HMAC_SIGNERS};
pub use claims_token::{
    base64_decode_bytes, init, new_map_claims, new_standard_claims,
    parse_unverified_standard_claims, parse_with_claims, parse_with_standard_claims,
};
pub use parse_unverified::parse_unverified_map_claims;
pub use standard_claims::StandardClaims;
pub use map_claims::MapClaims;

use claims_token::{borrow_hasher_bufs, claim_number, claim_string, decode_unverified_parts, find_signer, malformed_token, split_signature, split_token, truncated_token, verify_hmac};
