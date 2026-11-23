use crate::de_vec_nil;
use crate::ser_vec_nil;
use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::service_account_info::ServiceAccountInfo;

/// ListServiceAccountsResp is the response body of the list service accounts call
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListServiceAccountsResp {
    #[serde(rename = "accounts", serialize_with = "ser_vec_nil", deserialize_with = "de_vec_nil")]
    pub accounts: Vec<ServiceAccountInfo>,
}
