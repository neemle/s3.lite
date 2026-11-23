use crate::pkg::net as xnet;
use serde::{Deserialize, Serialize};
use crate::internal::logger::target::kafka::kafka::LogOnceFn;
use crate::internal::logger::target::kafka::kafka::ConfigTLS;
use crate::internal::logger::target::kafka::kafka::ConfigSASL;

// Config - kafka target arguments.
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(rename = "enable")]
    pub enabled: bool,
    #[serde(rename = "brokers")]
    pub brokers: Vec<xnet::Host>,
    #[serde(rename = "topic")]
    pub topic: String,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "tls")]
    pub tls: ConfigTLS,
    #[serde(rename = "sasl")]
    pub sasl: ConfigSASL,
    // Queue store
    #[serde(rename = "queueSize")]
    pub queue_size: isize,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,

    // Custom logger
    #[serde(skip)]
    pub log_once: Option<LogOnceFn>,
}
