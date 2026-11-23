use crate::de_vec_nil;
use crate::ser_vec_nil;
use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::service_account_info::ServiceAccountInfo;

/// ListAccessKeysResp is the response body of the list access keys call.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListAccessKeysResp {
    #[serde(rename = "serviceAccounts", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub service_accounts: Vec<ServiceAccountInfo>,
    #[serde(rename = "stsKeys", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub sts_keys: Vec<ServiceAccountInfo>,
}
