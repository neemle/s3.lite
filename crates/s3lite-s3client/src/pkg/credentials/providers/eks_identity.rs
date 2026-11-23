use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::base::Result;
use std::time::Duration;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use crate::pkg::credentials::credentials::{Provider, Value};
use crate::types::ErrorResponse;
use crate::xml;

// ---------------------------------------------------------------------------------------------
// IAM (EC2 / ECS / EKS web identity)

#[derive(Debug, Clone, Default)]
pub struct EKSIdentity {
    pub token_file: String,
    pub role_arn: String,
    pub role_session_name: String,
}
