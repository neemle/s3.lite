use crate::de_vec_nil;
use crate::ser_vec_nil;
use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::service_account_info::ServiceAccountInfo;

/// OpenIDUserAccessKeys contains the access keys of an OpenID user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenIDUserAccessKeys {
    #[serde(rename = "minioAccessKey")]
    pub srv_access_key: String,
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "readableName")]
    pub readable_name: String,
    #[serde(rename = "serviceAccounts", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub service_accounts: Vec<ServiceAccountInfo>,
    #[serde(rename = "stsKeys", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub sts_keys: Vec<ServiceAccountInfo>,
}
