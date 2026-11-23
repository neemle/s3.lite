use str_newtype;
use s3lite_time::Timestamp;
use anyhow::{anyhow, bail};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

// ---------------------------------------------------------------------------------------------
// Credentials (admin_types's)
// ---------------------------------------------------------------------------------------------

/// Credentials holds access and secret keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Credentials {
    #[serde(rename = "accessKey", skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "secretKey", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "sessionToken", skip_serializing_if = "String::is_empty")]
    pub session_token: String,
    // The unix epoch is a real value (the "never expires" sentinel of the server, `timeSentinel`) and is sent as is; only
    // a Credentials that was never filled in carries Go's zero time (year 1).
    #[serde(rename = "expiration")]
    pub expiration: Timestamp,
}

impl Default for Credentials {
    fn default() -> Self {
        Credentials {
            access_key: String::new(),
            secret_key: String::new(),
            session_token: String::new(),
            expiration: Timestamp(chrono::NaiveDate::from_ymd_opt(1, 1, 1).unwrap().and_hms_opt(0, 0, 0).unwrap().and_utc()),
        }
    }
}
