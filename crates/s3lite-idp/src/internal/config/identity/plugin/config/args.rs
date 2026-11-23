use crate::pkg::net as xnet;
use std::sync::Arc;
use crate::internal::arn;

// Args for authentication plugin.
#[derive(Clone, Default)]
pub struct Args {
    pub url: Option<xnet::URL>,
    pub auth_token: String,
    pub transport: Option<reqwest::Client>,
    pub close_resp_fn: Option<Arc<dyn Fn(reqwest::Response) + Send + Sync>>,

    pub role_policy: String,
    pub role_arn: arn::ARN,
}
