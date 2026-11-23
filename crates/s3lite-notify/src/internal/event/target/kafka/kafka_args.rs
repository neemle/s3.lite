use crate::pkg::net as xnet;
use s3lite_kafka as sk;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::existing_only;
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::kafka::kafka_conn::parse_kafka_version;
use crate::internal::event::target::kafka::kafka_args_tls::KafkaArgsTLS;
use crate::internal::event::target::kafka::kafka_args_sasl::KafkaArgsSASL;
use crate::internal::event::target::kafka::kafka_args_producer::KafkaArgsProducer;

// KafkaArgs - Kafka target arguments.
// Go json leaves a missing or null key at its zero value (the pre-KV config.json holds "brokers":null)
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KafkaArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "brokers")]
    pub brokers: Vec<xnet::Host>,
    #[serde(rename = "topic")]
    pub topic: String,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "batchSize")]
    pub batch_size: u32,
    #[serde(rename = "batchCommitTimeout", with = "s3lite_time::go_duration")]
    pub batch_commit_timeout: Duration,
    #[serde(rename = "tls")]
    pub tls: KafkaArgsTLS,
    #[serde(rename = "sasl")]
    pub sasl: KafkaArgsSASL,
    #[serde(rename = "producer")]
    pub producer: KafkaArgsProducer,
}

impl KafkaArgs {
// Validate KafkaArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        if self.brokers.is_empty() {
            return Err(anyhow!("no broker address found"));
        }
        self.brokers.iter().try_for_each(|broker| xnet::parse_host(&broker.string()).map(|_host| ()))?;
        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
        if self.version != "" {
            parse_kafka_version(&self.version)?;
        }
        if self.batch_size > 1
            && self.queue_dir == "" {
                return Err(anyhow!("batch should be enabled only if queue dir is enabled"));
            }
        if self.batch_commit_timeout > Duration::ZERO
            && (self.queue_dir == "" || self.batch_size <= 1) {
                return Err(anyhow!("batch commit timeout should be set only if queue dir is enabled and batch size > 1"));
            }
        Ok(())
    }
}
