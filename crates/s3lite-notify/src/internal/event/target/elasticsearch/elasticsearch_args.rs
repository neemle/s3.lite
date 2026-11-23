use crate::pkg::net as xnet;
use crate::internal::event::target::format::EventFormat;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

// Interface for elasticsearch client objects
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct ElasticsearchArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "format")]
    pub format: String,
    #[serde(rename = "url")]
    pub url: xnet::URL,
    #[serde(rename = "index")]
    pub index: String,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
    #[serde(skip)] // json:"-"
    pub transport: Option<Arc<reqwest::Client>>, // *http.Transport
    #[serde(rename = "username")]
    pub username: String,
    #[serde(rename = "password")]
    pub password: String,
}

impl ElasticsearchArgs {
// Validate ElasticsearchArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        if self.url.is_blank() {
            return Err(anyhow!("empty URL"));
        }
        EventFormat::parse(&self.format).map_err(|_| anyhow!("format value unrecognized"))?;
        if self.index == "" {
            return Err(anyhow!("empty index value"));
        }

        if (self.username == "" && self.password != "") || (self.username != "" && self.password == "") {
            return Err(anyhow!("username and password should be set in pairs"));
        }

        Ok(())
    }
}
