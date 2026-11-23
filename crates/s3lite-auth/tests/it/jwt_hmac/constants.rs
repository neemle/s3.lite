use crate::common::{b64, hs_sum, hs_token, now, token_with_header};
use s3lite_auth::jwt;
use s3lite_auth::jwt::jwtgo;

pub(super) const KEY: &[u8] = b"jwt-test-secret";
