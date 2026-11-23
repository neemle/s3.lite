//! `jwt`: the HMAC-only fast verifier for session tokens (`ParseWithClaims`, `ParseWithStandardClaims`).

mod constants;
mod claims_key;
mod standard_claims;

use constants::{KEY};
use claims_key::{claims_json, flags, parse};
