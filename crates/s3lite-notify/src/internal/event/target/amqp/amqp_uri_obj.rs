use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, is_offline_error, not_connected_if_refused};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use std::str::FromStr;

/// The Go JSON form of an amqp091.URI (Scheme, Host, Port, Username, Password, Vhost, ...).
#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub(super) struct AmqpUriObj {
    #[serde(rename = "Scheme")]
    pub(super) scheme: String,
    #[serde(rename = "Host")]
    pub(super) host: String,
    #[serde(rename = "Port")]
    pub(super) port: i64,
    #[serde(rename = "Username")]
    pub(super) username: String,
    #[serde(rename = "Password")]
    pub(super) password: String,
    #[serde(rename = "Vhost")]
    pub(super) vhost: String,
}
