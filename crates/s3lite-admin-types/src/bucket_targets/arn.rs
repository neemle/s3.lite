use crate::ServiceType;
use serde::{Deserialize, Serialize};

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
        format!("{}{}:{}:{}:{}", s3lite_kernel::domain::kernel::vendor::active().arn_prefix(), self.type_, self.region, self.id, self.bucket)
    }
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.string())
    }
}
