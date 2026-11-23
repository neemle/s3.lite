use crate::pkg::net as xnet;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::domain::kernel::roundtrip::RoundTripper;
use crate::internal::logger::target::http::http::LogOnceFn;

// Config http logger target
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "enabled")]
    pub enabled: bool,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "userAgent")]
    pub user_agent: String,
    #[serde(rename = "endpoint")]
    pub endpoint: Option<xnet::URL>,
    #[serde(rename = "authToken")]
    pub auth_token: String,
    #[serde(rename = "clientCert")]
    pub client_cert: String,
    #[serde(rename = "clientKey")]
    pub client_key: String,
    #[serde(rename = "batchSize")]
    pub batch_size: isize,
    #[serde(rename = "queueSize")]
    pub queue_size: isize,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "maxRetry")]
    pub max_retry: isize,
    #[serde(rename = "retryInterval")]
    pub retry_intvl: Duration,
    #[serde(rename = "string")]
    pub proxy: String,
    #[serde(skip)]
    pub transport: Option<Arc<dyn RoundTripper>>,
    #[serde(rename = "httpTimeout")]
    pub http_timeout: Duration,

    // How long a spare worker stays after the last worker was started while the queue is short: zero is 30 seconds.
    #[serde(skip)]
    pub idle_worker_lifetime: Duration,

    // Custom logger
    #[serde(skip)]
    pub log_once_if: Option<LogOnceFn>,
}
