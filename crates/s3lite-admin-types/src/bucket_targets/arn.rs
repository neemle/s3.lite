use crate::ServiceType;
use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::time::Duration;
use crate::users::{ser_go_time, str_newtype};
use crate::{Credentials, LatencyStat};

/// ARN is a struct to define arn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ARN {
    #[serde(rename = "Type")]
    pub type_: ServiceType,
    #[serde(rename = "ID")]
    pub id: String,
    #[serde(rename = "Region")]
    pub region: String,
    #[serde(rename = "Bucket")]
    pub bucket: String,
}

impl ARN {
/// Empty returns true if arn is empty
    pub fn empty(&self) -> bool {
        self.id == ""
    }

/// String returns string representation of the ARN
    pub fn string(&self) -> String {
        format!("arn:minio:{}:{}:{}:{}", self.type_, self.region, self.id, self.bucket)
    }
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}
