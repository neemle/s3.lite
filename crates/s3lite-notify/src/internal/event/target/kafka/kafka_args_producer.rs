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

// anonymous struct in Go: Producer struct {...} `json:"producer"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct KafkaArgsProducer {
    #[serde(rename = "compression")]
    pub compression: String,
    #[serde(rename = "compressionLevel")]
    pub compression_level: i32,
}
