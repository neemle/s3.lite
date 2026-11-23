use crate::domain::kernel::bpool;
use std::sync::LazyLock;
use anyhow::{anyhow, bail};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;
use base64::Engine;
use crate::jwt::parser::jwtgo::jwtgo;
use crate::jwt::parser::signing_method_hmac::SigningMethodHMAC;
use crate::jwt::parser::claims_token::{decode_unverified_parts, find_signer, malformed_token};
use crate::jwt::parser::map_claims::MapClaims;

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
    claims.map_claims = serde_json::from_slice::<jwtgo::MapClaims>(payload).map_err(malformed_token)?;
    find_signer(&alg)
}
