use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// LDAPSpecificAccessKeyInfo contains LDAP-specific information about an access key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LDAPSpecificAccessKeyInfo {
    #[serde(rename = "username")]
    pub username: String,
}
