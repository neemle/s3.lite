use super::*;
use serde_json::json;
use crate::jwt_v4::MapClaims;
use crate::jwt_v4::{VALIDATION_ERROR_EXPIRED, VALIDATION_ERROR_ISSUER};

#[path = "signing_method_tests/signing_method_digests_and_tokens.rs"]
mod signing_method_digests_and_tokens;
#[path = "signing_method_tests/signing_method_key_lookup.rs"]
mod signing_method_key_lookup;
use signing_method_digests_and_tokens::{BrokenClaims, hmac_method};
