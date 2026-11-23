use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::users::credentials::Credentials;

/// AddServiceAccountResp is the response body of the add service account admin call
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddServiceAccountResp {
    #[serde(rename = "credentials")]
    pub credentials: Credentials,
}
