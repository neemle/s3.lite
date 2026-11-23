use s3lite_auth::jwt_v4 as jwt;
use crate::common::{b64, hs_token, now, parse_text, token_with_header};
use s3lite_auth::jwt_v4::{Claims, MapClaims, Parser, SigningMethod, Token};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// Claims whose validation outcome is chosen by the `mode` member.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct TestClaims {
    #[serde(default)]
    pub(super) mode: String,
    #[serde(default)]
    pub(super) sub: String,
}

impl Claims for TestClaims {
    fn valid(&self) -> anyhow::Result<()> {
        match self.mode.as_str() {
            "validation" => Err(anyhow::Error::new(jwt::new_validation_error(
                "custom validation",
                jwt::VALIDATION_ERROR_ISSUER,
            ))),
            "plain" => Err(anyhow::anyhow!("plain failure")),
            _ => Ok(()),
        }
    }
    fn to_json(&self) -> anyhow::Result<Vec<u8>> {
        Ok(serde_json::to_vec(self)?)
    }
    fn from_json(&mut self, data: &[u8]) -> anyhow::Result<()> {
        *self = serde_json::from_slice(data)?;
        Ok(())
    }
}
