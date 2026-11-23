use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::open_id_user_access_keys::OpenIDUserAccessKeys;

/// ListAccessKeysOpenIDResp is the response body of the list access keys call for OpenID.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListAccessKeysOpenIDResp {
    #[serde(rename = "configName")]
    pub config_name: String,
    #[serde(rename = "users")]
    pub users: Vec<OpenIDUserAccessKeys>,
}
