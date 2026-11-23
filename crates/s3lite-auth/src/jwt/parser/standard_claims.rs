use crate::domain::kernel::bpool;
use std::sync::LazyLock;
use anyhow::{anyhow, bail};
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::SystemTime;
use base64::Engine;
use crate::jwt::parser::jwtgo::jwtgo;
use crate::jwt::parser::jsonparser::jsonparser;
use crate::jwt::parser::claims_token::{claim_number, claim_string};

// StandardClaims are basically standard claims with "accessKey"
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StandardClaims {
    #[serde(rename = "accessKey", default, skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(flatten)]
    pub standard_claims: jwtgo::StandardClaims,
}

impl StandardClaims {
// UnmarshalJSON provides custom JSON unmarshal.
    // This is mainly implemented for speed.
    pub fn unmarshal_json(&mut self, bytes: &[u8]) -> Result<()> {
        let claims = self;
        jsonparser::object_each(
            bytes,
            |key: &[u8], value: &[u8], data_type: jsonparser::ValueType, _: usize| -> Result<()> {
                claims.set_claim(key, value, data_type)
            },
        )
    }

/// set_claim - stores one JSON member into the matching field; unknown members are ignored.
    fn set_claim(&mut self, key: &[u8], value: &[u8], data_type: jsonparser::ValueType) -> Result<()> {
        match key {
            b"accessKey" => self.access_key = claim_string("accessKey", value, data_type)?,
            b"aud" => self.standard_claims.audience = claim_string("aud", value, data_type)?,
            b"exp" => self.standard_claims.expires_at = claim_number("exp", value, data_type)?,
            // Note: the original reports "exp" for a malformed "iat" too.
            b"iat" => self.standard_claims.issued_at = claim_number("exp", value, data_type)?,
            b"iss" => self.standard_claims.issuer = claim_string("iss", value, data_type)?,
            b"nbf" => self.standard_claims.not_before = claim_number("nbf", value, data_type)?,
            b"sub" => self.standard_claims.subject = claim_string("sub", value, data_type)?,
            // Ignore unknown fields
            _ => {}
        }
        Ok(())
    }
}

impl StandardClaims {
// SetExpiry sets expiry in unix epoch secs
    pub fn set_expiry(&mut self, expiry: SystemTime) {
        self.standard_claims.expires_at = expiry
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as i64)
            .unwrap_or_else(|before_epoch| -(before_epoch.duration().as_secs() as i64));
    }

// SetAccessKey sets access key as jwt subject and custom
    // "accessKey" field.
    pub fn set_access_key(&mut self, access_key: &str) {
        self.standard_claims.subject = access_key.to_string();
        self.access_key = access_key.to_string();
    }

// Valid - implements https://godoc.org/github.com/golang-jwt/jwt#Claims compatible
    // claims interface, additionally validates "accessKey" fields.
    pub fn valid(&self) -> Result<()> {
        self.standard_claims.valid()?;

        if self.access_key == "" && self.standard_claims.subject == "" {
            return Err(anyhow::Error::new(jwtgo::new_validation_error(
                "accessKey/sub missing",
                jwtgo::VALIDATION_ERROR_CLAIMS_INVALID,
            )));
        }

        Ok(())
    }
}
