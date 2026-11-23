use s3lite_auth::jwt_v4 as jwt;
use crate::common::{b64, hs_token, now, parse_text, token_with_header};
use s3lite_auth::jwt_v4::{Claims, MapClaims, Parser, SigningMethod, Token};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) type KeyFn = Box<dyn Fn(&Token) -> anyhow::Result<Vec<u8>>>;
