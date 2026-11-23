use crate::info::is_zero_i64;
use base64::Engine as _;
use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};

/// TierS3 represents the remote tier configuration for AWS S3 compatible backend.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TierS3 {
    #[serde(rename = "Name", skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(rename = "Endpoint", skip_serializing_if = "String::is_empty")]
    pub endpoint: String,
    #[serde(rename = "AccessKey", skip_serializing_if = "String::is_empty")]
    pub access_key: String,
    #[serde(rename = "SecretKey", skip_serializing_if = "String::is_empty")]
    pub secret_key: String,
    #[serde(rename = "Bucket", skip_serializing_if = "String::is_empty")]
    pub bucket: String,
    #[serde(rename = "Prefix", skip_serializing_if = "String::is_empty")]
    pub prefix: String,
    #[serde(rename = "Region", skip_serializing_if = "String::is_empty")]
    pub region: String,
    #[serde(rename = "StorageClass", skip_serializing_if = "String::is_empty")]
    pub storage_class: String,

    #[serde(rename = "AWSRole", skip_serializing_if = "std::ops::Not::not")]
    pub aws_role: bool,
    #[serde(rename = "AWSRoleWebIdentityTokenFile", skip_serializing_if = "String::is_empty")]
    pub aws_role_web_identity_token_file: String,
    #[serde(rename = "AWSRoleARN", skip_serializing_if = "String::is_empty")]
    pub aws_role_arn: String,
    #[serde(rename = "AWSRoleSessionName", skip_serializing_if = "String::is_empty")]
    pub aws_role_session_name: String,
    #[serde(rename = "AWSRoleDurationSeconds", skip_serializing_if = "is_zero_i64")]
    pub aws_role_duration_seconds: i64,
}
