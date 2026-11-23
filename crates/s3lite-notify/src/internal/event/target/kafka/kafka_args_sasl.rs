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

// anonymous struct in Go: SASL struct {...} `json:"sasl"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct KafkaArgsSASL {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "username")]
    pub user: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "mechanism")]
    pub mechanism: String,
}
