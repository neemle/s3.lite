//! PORT OF go-src/internal/arn/arn.go (133 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Copyright (c) 2015-2023 MinIO, Inc.
// (GNU AGPLv3, see original source header)

// ARN structure:
//
// arn:partition:service:region:account-id:resource-type/resource-id
//
// In this implementation, account-id is empty.
//
// Reference: https://docs.aws.amazon.com/general/latest/gr/aws-arns-and-namespaces.html

pub const arnPrefixArn: &str = "arn";
pub const arnPartitionMinio: &str = "minio";
pub const arnServiceIAM: &str = "iam";
pub const arnResourceTypeRole: &str = "role";

/// ARN - representation of resources based on AWS ARNs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ARN {
    pub Partition: String,
    pub Service: String,
    pub Region: String,
    pub ResourceType: String,
    pub ResourceID: String,
}

/// Allows english letters, numbers, '.', '-', '_' and '/'. Starts with a
/// letter or digit. At least 1 character long.
pub static validResourceIDRegex: once_cell::sync::Lazy<regex::Regex> =
    once_cell::sync::Lazy::new(|| regex::Regex::new(r"[A-Za-z0-9_/\.-]+$").unwrap());

/// NewIAMRoleARN - returns an ARN for a role in s3.lite.
pub fn NewIAMRoleARN(resourceID: &str, serverRegion: &str) -> Result<ARN> {
    if !validResourceIDRegex.is_match(resourceID) {
        return Err(anyhow!("invalid resource ID: {}", resourceID));
    }
    Ok(ARN {
        Partition: arnPartitionMinio.to_string(),
        Service: arnServiceIAM.to_string(),
        Region: serverRegion.to_string(),
        ResourceType: arnResourceTypeRole.to_string(),
        ResourceID: resourceID.to_string(),
    })
}

impl ARN {
    /// String - returns string representation of the ARN.
    pub fn String(&self) -> String {
        [
            arnPrefixArn,
            &self.Partition,
            &self.Service,
            &self.Region,
            "", // account-id is always empty in this implementation
            &format!("{}/{}", self.ResourceType, self.ResourceID),
        ]
        .join(":")
    }
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

/// Parse - parses an ARN string into a type.
pub fn Parse(arnStr: &str) -> Result<ARN> {
    let ps: Vec<&str> = arnStr.split(':').collect();
    if ps.len() != 6 || ps[0] != arnPrefixArn {
        return Err(anyhow!("invalid ARN string format"));
    }

    if ps[1] != arnPartitionMinio {
        return Err(anyhow!("invalid ARN - bad partition field"));
    }

    if ps[2] != arnServiceIAM {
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

    if res[0] != arnResourceTypeRole {
        return Err(anyhow!("invalid ARN: resource type is invalid"));
    }

    if !validResourceIDRegex.is_match(res[1]) {
        return Err(anyhow!("invalid resource ID: {}", res[1]));
    }

    Ok(ARN {
        Partition: arnPartitionMinio.to_string(),
        Service: arnServiceIAM.to_string(),
        Region: ps[3].to_string(),
        ResourceType: arnResourceTypeRole.to_string(),
        ResourceID: res[1].to_string(),
    })
}
