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

// anonymous struct `SASL` of Config
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ConfigSASL {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "username")]
    pub user: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "mechanism")]
    pub mechanism: String,
}
