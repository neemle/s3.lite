use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::{EventFormat, json_bytes};
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::{event, logger, once, store};
use std::path::Path;

// RedisAccessEvent holds event log data and timestamp
#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct RedisAccessEvent {
    #[serde(rename = "Event")]
    pub event: Vec<event::Event>,
    #[serde(rename = "EventTime")]
    pub event_time: String,
}
