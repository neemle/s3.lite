//! PORT OF go-src/internal/config/lambda/event/arn.go (62 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// ARN - SQS resource name representation.
// (Go embeds TargetID; promoted fields accessed via .TargetID.ID / .TargetID.Name)
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ARN {
    pub TargetID: TargetID,
    pub region: String,
}

impl ARN {
    // String - returns string representation.
    pub fn String(&self) -> String {
        if self.TargetID.ID == "" && self.TargetID.Name == "" && self.region == "" {
            return String::new();
        }

        "arn:minio:s3-object-lambda:".to_string() + &self.region + ":" + &self.TargetID.String()
    }
}

impl std::fmt::Display for ARN {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.String())
    }
}

// ParseARN - parses string to ARN.
pub fn ParseARN(s: &str) -> std::result::Result<ARN, ErrInvalidARN> {
    // ARN must be in the format of arn:minio:s3-object-lambda:<REGION>:<ID>:<TYPE>
    if !s.starts_with("arn:minio:s3-object-lambda:") {
        return Err(ErrInvalidARN { ARN: s.to_string() });
    }

    let tokens: Vec<&str> = s.split(':').collect();
    if tokens.len() != 6 {
        return Err(ErrInvalidARN { ARN: s.to_string() });
    }

    if tokens[4] == "" || tokens[5] == "" {
        return Err(ErrInvalidARN { ARN: s.to_string() });
    }

    Ok(ARN {
        region: tokens[3].to_string(),
        TargetID: TargetID {
            ID: tokens[4].to_string(),
            Name: tokens[5].to_string(),
        },
    })
}
