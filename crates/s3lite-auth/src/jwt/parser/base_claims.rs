use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

pub const VALIDATION_ERROR_MALFORMED: u32 = 1 << 0;
pub const VALIDATION_ERROR_UNVERIFIABLE: u32 = 1 << 1;
pub const VALIDATION_ERROR_SIGNATURE_INVALID: u32 = 1 << 2;
pub const VALIDATION_ERROR_AUDIENCE: u32 = 1 << 3;
pub const VALIDATION_ERROR_EXPIRED: u32 = 1 << 4;
pub const VALIDATION_ERROR_ISSUED_AT: u32 = 1 << 5;
pub const VALIDATION_ERROR_ISSUER: u32 = 1 << 6;
pub const VALIDATION_ERROR_NOT_VALID_YET: u32 = 1 << 7;
pub const VALIDATION_ERROR_ID: u32 = 1 << 8;
pub const VALIDATION_ERROR_CLAIMS_INVALID: u32 = 1 << 9;

#[derive(Debug, Clone)]
pub struct ValidationError {
    pub inner: Option<String>,
    pub errors: u32,
    pub text: String,
}

impl std::fmt::Display for ValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(inner) = &self.inner {
            return write!(f, "{}", inner);
        }
        if !self.text.is_empty() {
            return write!(f, "{}", self.text);
        }
        write!(f, "token is invalid")
    }
}
impl std::error::Error for ValidationError {}

pub fn new_validation_error(error_text: &str, error_flags: u32) -> ValidationError {
    ValidationError {
        inner: None,
        errors: error_flags,
        text: error_text.to_string(),
    }
}

pub fn err_signature_invalid() -> anyhow::Error {
    anyhow!("signature is invalid")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StandardClaims {
    #[serde(rename = "aud", default)]
    pub audience: String,
    #[serde(rename = "exp", default)]
    pub expires_at: i64,
    #[serde(rename = "jti", default)]
    pub id: String,
    #[serde(rename = "iat", default)]
    pub issued_at: i64,
    #[serde(rename = "iss", default)]
    pub issuer: String,
    #[serde(rename = "nbf", default)]
    pub not_before: i64,
    #[serde(rename = "sub", default)]
    pub subject: String,
}

/// unix_now - current time as Unix seconds (0 if the clock is before the epoch).
fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// validation_outcome - Ok when no flag is set, otherwise the ValidationError for the first flag in priority order.
fn validation_outcome(errs: u32) -> Result<()> {
    if errs == 0 {
        return Ok(());
    }
    // only the three time flags can be set here; the last one is the remaining case
    let text = if errs & VALIDATION_ERROR_EXPIRED != 0 {
        "Token is expired"
    } else if errs & VALIDATION_ERROR_ISSUED_AT != 0 {
        "Token used before issued"
    } else {
        "Token is not valid yet"
    };
    Err(anyhow::Error::new(new_validation_error(text, errs)))
}

impl StandardClaims {
    pub fn valid(&self) -> Result<()> {
        let now = unix_now();
        let mut errs = 0u32;
        if self.expires_at != 0 && now > self.expires_at {
            errs |= VALIDATION_ERROR_EXPIRED;
        }
        if self.issued_at != 0 && now < self.issued_at {
            errs |= VALIDATION_ERROR_ISSUED_AT;
        }
        if self.not_before != 0 && now < self.not_before {
            errs |= VALIDATION_ERROR_NOT_VALID_YET;
        }
        validation_outcome(errs)
    }
}

pub type MapClaims = serde_json::Map<String, serde_json::Value>;

pub fn map_claims_valid(claims: &MapClaims) -> Result<()> {
    let now = unix_now();
    let claim = |key: &str| claims.get(key).and_then(serde_json::Value::as_f64).map(|f| f as i64);
    let mut errs = 0u32;
    if claim("exp").is_some_and(|exp| now > exp) {
        errs |= VALIDATION_ERROR_EXPIRED;
    }
    if claim("iat").is_some_and(|iat| now < iat) {
        errs |= VALIDATION_ERROR_ISSUED_AT;
    }
    if claim("nbf").is_some_and(|nbf| now < nbf) {
        errs |= VALIDATION_ERROR_NOT_VALID_YET;
    }
    validation_outcome(errs)
}
#[cfg(test)]
#[path = "base_claims_tests.rs"]
mod base_claims_tests;
