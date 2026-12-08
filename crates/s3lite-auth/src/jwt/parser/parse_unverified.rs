use crate::prelude::Result;
use crate::jwt::parser::base_claims;
use crate::jwt::parser::SigningMethodHMAC;
use crate::jwt::parser::claims_token::{decode_unverified_parts, find_signer, malformed_token};
use crate::jwt::parser::MapClaims;

// ParseUnverifiedMapClaims - WARNING: Don't use this method unless you know what you're doing
//
// This method parses the token but doesn't validate the signature. It's only
// ever useful in cases where you know the signature is valid (because it has
// been checked previously in the stack) and you want to extract values from
// it.
pub fn parse_unverified_map_claims(
    token: &[u8],
    claims: &mut MapClaims,
    buffer: &mut [u8],
) -> Result<&'static SigningMethodHMAC> {
    let (alg, payload) = decode_unverified_parts(token, buffer)?;
    claims.map_claims = serde_json::from_slice::<base_claims::MapClaims>(payload).map_err(malformed_token)?;
    find_signer(&alg)
}
#[cfg(test)]
#[path = "parse_unverified_tests.rs"]
mod parse_unverified_tests;
