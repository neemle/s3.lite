use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::service_account_info::ServiceAccountInfo;

/// ListAccessKeysLDAPResp is the response body of the list access keys call for LDAP.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListAccessKeysLDAPResp {
    #[serde(rename = "serviceAccounts", skip_serializing_if = "Vec::is_empty")]
    pub service_accounts: Vec<ServiceAccountInfo>,
    #[serde(rename = "stsKeys", skip_serializing_if = "Vec::is_empty")]
    pub sts_keys: Vec<ServiceAccountInfo>,
}
