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

// github.com/rabbitmq/amqp091-go -> `lapin` crate
// TODO(port): amqp091.URI -> kept as its string form (URI.String())
pub(crate) type AmqpURI = String;
