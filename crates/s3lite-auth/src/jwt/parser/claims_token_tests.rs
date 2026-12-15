use super::*;
use hmac::Mac;
use std::cell::RefCell;
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "claims_token_tests/claims_token_claims.rs"]
mod claims_token_claims;
#[path = "claims_token_tests/claims_token_maps.rs"]
mod claims_token_maps;
use claims_token_claims::{SECRET, hmac_of, signed, validation};
