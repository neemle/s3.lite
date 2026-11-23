use base64::Engine as _;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::any::Any;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use serde_json::{Map, Value};
use crate::jwt_v4::constants::{VALIDATION_ERROR_EXPIRED, VALIDATION_ERROR_ISSUED_AT, VALIDATION_ERROR_NOT_VALID_YET};
use crate::jwt_v4::signing_method::{now_unix, number_of, v_err};
use crate::jwt_v4::claims::Claims;
use crate::jwt_v4::map_claims_ext::MapClaimsExt;

/// MapClaims is a claims type that uses the map[string]interface{} for JSON decoding.
pub type MapClaims = Map<String, Value>;

impl MapClaimsExt for MapClaims {
    // VerifyExpiresAt compares the exp claim against cmp (cmp <= exp).
    fn verify_expires_at(&self, cmp: i64, request: bool) -> bool {
        self.get("exp").and_then(number_of).map_or(!request, |exp| cmp as f64 <= exp)
    }

    // VerifyIssuedAt compares the iat claim against cmp (cmp >= iat).
    fn verify_issued_at(&self, cmp: i64, request: bool) -> bool {
        self.get("iat").and_then(number_of).map_or(!request, |iat| cmp as f64 >= iat)
    }

    // VerifyNotBefore compares the nbf claim against cmp (cmp >= nbf).
    fn verify_not_before(&self, cmp: i64, request: bool) -> bool {
        self.get("nbf").and_then(number_of).map_or(!request, |nbf| cmp as f64 >= nbf)
    }
}

impl Claims for MapClaims {
    // Valid validates time based claims "exp, iat, nbf".
    // There is no accounting for clock skew.
    // As well, if any of the above claims are not in the token, it will still
    // be considered a valid claim.
    fn valid(&self) -> Result<()> {
        let mut flags = 0u32;
        let mut text = String::new();
        let now = now_unix();
        if !self.verify_expires_at(now, false) {
            text = "Token is expired".to_string();
            flags |= VALIDATION_ERROR_EXPIRED;
        }
        if !self.verify_issued_at(now, false) {
            text = "Token used before issued".to_string();
            flags |= VALIDATION_ERROR_ISSUED_AT;
        }
        if !self.verify_not_before(now, false) {
            text = "Token is not valid yet".to_string();
            flags |= VALIDATION_ERROR_NOT_VALID_YET;
        }
        if flags == 0 {
            return Ok(());
        }
        Err(v_err(&text, flags))
    }

    fn to_json(&self) -> Result<Vec<u8>> {
        serde_json::to_vec(self).map_err(anyhow::Error::from)
    }

    fn from_json(&mut self, data: &[u8]) -> Result<()> {
        serde_json::from_slice(data).map(|claims| *self = claims).map_err(anyhow::Error::from)
    }
}
