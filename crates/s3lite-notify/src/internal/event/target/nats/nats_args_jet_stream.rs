use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::deliver_stored;
use std::time::Duration;

// anonymous struct in Go: JetStream struct {...} `json:"jetStream"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NATSArgsJetStream {
    #[serde(rename = "enable")]
    pub enable: bool,
}
