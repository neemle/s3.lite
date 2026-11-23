use s3lite_time::Timestamp;
use anyhow::anyhow;
use crate::base::Result;
use std::time::Duration;
use chrono::{DateTime, Utc};
use parking_lot::Mutex;
use crate::pkg::credentials::credentials::{Provider, Value};
use crate::types::ErrorResponse;
use crate::xml;

/// The process environment the IAM provider reads: where the web identity token is, which role to assume and how the
/// container credentials endpoint is reached.
#[derive(Debug, Default, Clone)]
pub(crate) struct IamEnvironment {
    pub region: String,
    pub web_identity_token_file: String,
    pub role_arn: String,
    pub role_session_name: String,
    pub container_relative_uri: Option<String>,
    pub container_full_uri: Option<String>,
    pub container_token: String,
    pub container_token_file: String,
}

impl IamEnvironment {
/// Whether the environment names a container credentials endpoint.
    pub(crate) fn has_container_endpoint(&self) -> bool {
        self.container_relative_uri.is_some() || self.container_full_uri.is_some()
    }

pub(crate) fn from_process() -> IamEnvironment {
        let text = |name: &str| std::env::var(name).unwrap_or_default();
        IamEnvironment {
            region: text("AWS_REGION"),
            web_identity_token_file: text("AWS_WEB_IDENTITY_TOKEN_FILE"),
            role_arn: text("AWS_ROLE_ARN"),
            role_session_name: text("AWS_ROLE_SESSION_NAME"),
            container_relative_uri: std::env::var("AWS_CONTAINER_CREDENTIALS_RELATIVE_URI").ok(),
            container_full_uri: std::env::var("AWS_CONTAINER_CREDENTIALS_FULL_URI").ok(),
            container_token: text("AWS_CONTAINER_AUTHORIZATION_TOKEN"),
            container_token_file: text("AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE"),
        }
    }
}
