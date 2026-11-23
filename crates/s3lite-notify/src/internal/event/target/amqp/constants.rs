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

// AMQP input constants.
//
// ST1003 We cannot change these exported names.
//
//nolint:staticcheck
pub(crate) const AMQP_QUEUE_DIR: &str = "queue_dir";

pub(crate) const AMQP_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const AMQP_URL: &str = "url";

pub(crate) const AMQP_EXCHANGE: &str = "exchange";

pub(crate) const AMQP_ROUTING_KEY: &str = "routing_key";

pub(crate) const AMQP_EXCHANGE_TYPE: &str = "exchange_type";

pub(crate) const AMQP_DELIVERY_MODE: &str = "delivery_mode";

pub(crate) const AMQP_MANDATORY: &str = "mandatory";

pub(crate) const AMQP_IMMEDIATE: &str = "immediate";

pub(crate) const AMQP_DURABLE: &str = "durable";

pub(crate) const AMQP_INTERNAL: &str = "internal";

pub(crate) const AMQP_NO_WAIT: &str = "no_wait";

pub(crate) const AMQP_AUTO_DELETED: &str = "auto_deleted";

pub(crate) const AMQP_PUBLISHER_CONFIRMS: &str = "publisher_confirms";

pub(crate) const ENV_AMQP_ENABLE: &str = "S3LITE_NOTIFY_AMQP_ENABLE";

pub(crate) const ENV_AMQPURL: &str = "S3LITE_NOTIFY_AMQP_URL";

pub(crate) const ENV_AMQP_EXCHANGE: &str = "S3LITE_NOTIFY_AMQP_EXCHANGE";

pub(crate) const ENV_AMQP_ROUTING_KEY: &str = "S3LITE_NOTIFY_AMQP_ROUTING_KEY";

pub(crate) const ENV_AMQP_EXCHANGE_TYPE: &str = "S3LITE_NOTIFY_AMQP_EXCHANGE_TYPE";

pub(crate) const ENV_AMQP_DELIVERY_MODE: &str = "S3LITE_NOTIFY_AMQP_DELIVERY_MODE";

pub(crate) const ENV_AMQP_MANDATORY: &str = "S3LITE_NOTIFY_AMQP_MANDATORY";

pub(crate) const ENV_AMQP_IMMEDIATE: &str = "S3LITE_NOTIFY_AMQP_IMMEDIATE";

pub(crate) const ENV_AMQP_DURABLE: &str = "S3LITE_NOTIFY_AMQP_DURABLE";

pub(crate) const ENV_AMQP_INTERNAL: &str = "S3LITE_NOTIFY_AMQP_INTERNAL";

pub(crate) const ENV_AMQP_NO_WAIT: &str = "S3LITE_NOTIFY_AMQP_NO_WAIT";

pub(crate) const ENV_AMQP_AUTO_DELETED: &str = "S3LITE_NOTIFY_AMQP_AUTO_DELETED";

pub(crate) const ENV_AMQP_PUBLISHER_CONFIRMS: &str = "S3LITE_NOTIFY_AMQP_PUBLISHING_CONFIRMS";

pub(crate) const ENV_AMQP_QUEUE_DIR: &str = "S3LITE_NOTIFY_AMQP_QUEUE_DIR";

pub(crate) const ENV_AMQP_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_AMQP_QUEUE_LIMIT";
