use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use crate::internal::http::TlsConfig;
use std::sync::Arc;
use std::path::Path;

// WebhookArgs - Webhook target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WebhookArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "endpoint")]
    pub endpoint: crate::pkg::net::URL,
    #[serde(rename = "authToken")]
    pub auth_token: String,
    #[serde(skip)]
    pub transport: Option<Arc<reqwest::Client>>,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
    #[serde(rename = "clientCert")]
    pub client_cert: String,
    #[serde(rename = "clientKey")]
    pub client_key: String,
    #[serde(skip)]
    pub tls: TlsConfig,
}

impl WebhookArgs {
// Validate WebhookArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        if self.endpoint.is_blank() {
            return Err(anyhow!("endpoint empty"));
        }
        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
        if self.client_cert != "" && self.client_key == "" || self.client_cert == "" && self.client_key != "" {
            return Err(anyhow!("cert and key must be specified as a pair"));
        }
        Ok(())
    }
}
