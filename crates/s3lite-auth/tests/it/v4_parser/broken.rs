use s3lite_auth::jwt_v4 as jwt;
use crate::common::{b64, hs_token, now, parse_text, token_with_header};
use s3lite_auth::jwt_v4::{Claims, MapClaims, Parser, SigningMethod, Token};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) struct Broken(pub(super) Vec<u8>);

impl Claims for Broken {
    fn valid(&self) -> anyhow::Result<()> {
        Ok(())
    }
    fn to_json(&self) -> anyhow::Result<Vec<u8>> {
        if self.0.is_empty() {
            anyhow::bail!("cannot encode")
        }
        Ok(self.0.clone())
    }
    fn from_json(&mut self, _: &[u8]) -> anyhow::Result<()> {
        Ok(())
    }
}
