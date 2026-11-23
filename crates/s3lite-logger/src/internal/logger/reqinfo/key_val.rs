use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::auth;
use s3lite_ctx::Ctx;

// KeyVal - appended to ReqInfo.Tags
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyVal {
    #[serde(rename = "Key")]
    pub key: String,
    #[serde(rename = "Val")]
    pub val: String,
}
