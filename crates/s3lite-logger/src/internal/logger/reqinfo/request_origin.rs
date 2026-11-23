use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::auth;
use s3lite_ctx::Ctx;

// RequestOrigin - who sent a request and which call it is: the identity fields `new_req_info` fills (the empty string stays empty).
#[derive(Clone, Copy, Debug, Default)]
pub struct RequestOrigin<'a> {
    pub remote_host: &'a str,
    pub user_agent: &'a str,
    pub deployment_id: &'a str,
    pub request_id: &'a str,
    pub api: &'a str,
}
