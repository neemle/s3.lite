use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::logger::target::{http, kafka};
use crate::internal::logger::config::Console;

// Config console and http logger targets
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "console")]
    pub console: Console,
    #[serde(rename = "http")]
    pub http: HashMap<String, http::Config>,
    #[serde(rename = "audit")]
    pub audit_webhook: HashMap<String, http::Config>,
    #[serde(rename = "audit_kafka")]
    pub audit_kafka: HashMap<String, kafka::Config>,
}
