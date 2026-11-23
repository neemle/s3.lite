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

// NATS related constants
pub(crate) const NATS_ADDRESS: &str = "address";

pub(crate) const NATS_SUBJECT: &str = "subject";

pub(crate) const NATS_USERNAME: &str = "username";

pub(crate) const NATS_USER_CREDENTIALS: &str = "user_credentials";

pub(crate) const NATS_PASSWORD: &str = "password";

pub(crate) const NATS_TOKEN: &str = "token";

pub(crate) const NATSN_KEY_SEED: &str = "nkey_seed";

pub(crate) const NATSTLS: &str = "tls";

pub(crate) const NATSTLS_SKIP_VERIFY: &str = "tls_skip_verify";

pub(crate) const NATSTLS_HANDSHAKE_FIRST: &str = "tls_handshake_first";

pub(crate) const NATS_PING_INTERVAL: &str = "ping_interval";

pub(crate) const NATS_QUEUE_DIR: &str = "queue_dir";

pub(crate) const NATS_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const NATS_CERT_AUTHORITY: &str = "cert_authority";

pub(crate) const NATS_CLIENT_CERT: &str = "client_cert";

pub(crate) const NATS_CLIENT_KEY: &str = "client_key";

// JetStream constants
pub(crate) const NATS_JET_STREAM: &str = "jetstream";

pub(crate) const ENV_NATS_ENABLE: &str = "S3LITE_NOTIFY_NATS_ENABLE";

pub(crate) const ENV_NATS_ADDRESS: &str = "S3LITE_NOTIFY_NATS_ADDRESS";

pub(crate) const ENV_NATS_SUBJECT: &str = "S3LITE_NOTIFY_NATS_SUBJECT";

pub(crate) const ENV_NATS_USERNAME: &str = "S3LITE_NOTIFY_NATS_USERNAME";

pub(crate) const ENV_NATS_USER_CREDENTIALS: &str = "S3LITE_NOTIFY_NATS_USER_CREDENTIALS";

pub(crate) const ENV_NATS_PASSWORD: &str = "S3LITE_NOTIFY_NATS_PASSWORD";

pub(crate) const ENV_NATS_TOKEN: &str = "S3LITE_NOTIFY_NATS_TOKEN";

pub(crate) const ENV_NATSN_KEY_SEED: &str = "S3LITE_NOTIFY_NATS_NKEY_SEED";

pub(crate) const ENV_NATSTLS: &str = "S3LITE_NOTIFY_NATS_TLS";

pub(crate) const ENV_NATSTLS_SKIP_VERIFY: &str = "S3LITE_NOTIFY_NATS_TLS_SKIP_VERIFY";

pub(crate) const ENV_NATS_TLS_HANDSHAKE_FIRST: &str = "S3LITE_NOTIFY_NATS_TLS_HANDSHAKE_FIRST";

pub(crate) const ENV_NATS_PING_INTERVAL: &str = "S3LITE_NOTIFY_NATS_PING_INTERVAL";

pub(crate) const ENV_NATS_QUEUE_DIR: &str = "S3LITE_NOTIFY_NATS_QUEUE_DIR";

pub(crate) const ENV_NATS_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_NATS_QUEUE_LIMIT";

pub(crate) const ENV_NATS_CERT_AUTHORITY: &str = "S3LITE_NOTIFY_NATS_CERT_AUTHORITY";

pub(crate) const ENV_NATS_CLIENT_CERT: &str = "S3LITE_NOTIFY_NATS_CLIENT_CERT";

pub(crate) const ENV_NATS_CLIENT_KEY: &str = "S3LITE_NOTIFY_NATS_CLIENT_KEY";

// Jetstream constants
pub(crate) const ENV_NATS_JET_STREAM: &str = "S3LITE_NOTIFY_NATS_JETSTREAM";

/// How long closing a target waits for a connection to flush its buffer: a server that is gone never lets it finish.
#[cfg(feature = "nats")]
pub(super) const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);
