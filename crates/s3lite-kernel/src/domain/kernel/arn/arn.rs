//! PORT OF go-src/internal/arn/arn.go (133 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use base64::Engine as _;

// Copyright (c) 2015-2023 MinIO, Inc.
// (GNU AGPLv3, see original source header)

// ARN structure:
//
// arn:partition:service:region:account-id:resource-type/resource-id
//
// In this implementation, account-id is empty.
//
// Reference: https://docs.aws.amazon.com/general/latest/gr/aws-arns-and-namespaces.html

pub(crate) const ARN_PREFIX_ARN: &str = "arn";
pub(crate) const ARN_PARTITION_SRV: &str = "minio";
pub(crate) const ARN_SERVICE_IAM: &str = "iam";
pub(crate) const ARN_RESOURCE_TYPE_ROLE: &str = "role";

/// ARN - representation of resources based on AWS ARNs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ARN {
    #[serde(rename = "Partition")]
    pub partition: String,
    #[serde(rename = "Service")]
    pub service: String,
    #[serde(rename = "Region")]
    pub region: String,
    #[serde(rename = "ResourceType")]
    pub resource_type: String,
    #[serde(rename = "ResourceID")]
    pub resource_id: String,
}

/// Allows english letters, numbers, '.', '-', '_' and '/'. Starts with a
/// letter or digit. At least 1 character long.
pub(crate) static VALID_RESOURCE_ID_REGEX: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"[A-Za-z0-9_/\.-]+$").unwrap());

/// NewIAMRoleARN - returns an ARN for a role in s3.lite.
pub fn new_iam_role_arn(resource_id: &str, server_region: &str) -> Result<ARN> {
    if !VALID_RESOURCE_ID_REGEX.is_match(resource_id) {
        return Err(anyhow!("invalid resource ID: {}", resource_id));
    }
    Ok(ARN {
        partition: ARN_PARTITION_SRV.to_string(),
        service: ARN_SERVICE_IAM.to_string(),
        region: server_region.to_string(),
        resource_type: ARN_RESOURCE_TYPE_ROLE.to_string(),
        resource_id: resource_id.to_string(),
    })
}

impl ARN {
    /// String - returns string representation of the ARN.
    pub fn string(&self) -> String {
        [
            ARN_PREFIX_ARN,
            &self.partition,
            &self.service,
            &self.region,
            "", // account-id is always empty in this implementation
            &format!("{}/{}", self.resource_type, self.resource_id),
        ]
        .join(":")
    }
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.string())
    }
}

/// Parse - parses an ARN string into a type.
pub fn parse_text(arn_str: &str) -> Result<ARN> {
    let ps: Vec<&str> = arn_str.split(':').collect();
    if ps.len() != 6 || ps[0] != ARN_PREFIX_ARN {
        return Err(anyhow!("invalid ARN string format"));
    }

    if ps[1] != ARN_PARTITION_SRV {
        return Err(anyhow!("invalid ARN - bad partition field"));
    }

    if ps[2] != ARN_SERVICE_IAM {
        return Err(anyhow!("invalid ARN - bad service field"));
    }

    // ps[3] is region and is not validated here. If the region is invalid,
    // the ARN would not match any configured ARNs in the server.
    if ps[4] != "" {
        return Err(anyhow!("invalid ARN - unsupported account-id field"));
    }

    let res: Vec<&str> = ps[5].splitn(2, '/').collect();
    if res.len() != 2 {
        return Err(anyhow!("invalid ARN - resource does not contain a \"/\""));
    }

    if res[0] != ARN_RESOURCE_TYPE_ROLE {
        return Err(anyhow!("invalid ARN: resource type is invalid"));
    }

    if !VALID_RESOURCE_ID_REGEX.is_match(res[1]) {
        return Err(anyhow!("invalid resource ID: {}", res[1]));
    }

    Ok(ARN {
        partition: ARN_PARTITION_SRV.to_string(),
        service: ARN_SERVICE_IAM.to_string(),
        region: ps[3].to_string(),
        resource_type: ARN_RESOURCE_TYPE_ROLE.to_string(),
        resource_id: res[1].to_string(),
    })
}
