use crate::pkg::net as xnet;
use crate::internal::logger::target::loggertypes as types;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use crossbeam_channel::{Receiver, Sender, bounded};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use crate::internal::{once, store};
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use std::time::Duration;
use std::path::Path;
use crate::internal::logger::target::stored::existing_only;
use crate::internal::logger::target::kafka::kafka::log_once_fn::LogOnceFn;
use crate::internal::logger::target::kafka::kafka::config_tls::ConfigTLS;
use crate::internal::logger::target::kafka::kafka::config_sasl::ConfigSASL;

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
