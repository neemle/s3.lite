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

// Kafka input constants
pub(crate) const KAFKA_BROKERS: &str = "brokers";

pub(crate) const KAFKA_TOPIC: &str = "topic";

pub(crate) const KAFKA_QUEUE_DIR: &str = "queue_dir";

pub(crate) const KAFKA_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const KAFKA_TLS: &str = "tls";

pub(crate) const KAFKA_TLS_SKIP_VERIFY: &str = "tls_skip_verify";

pub(crate) const KAFKA_TLS_CLIENT_AUTH: &str = "tls_client_auth";

pub(crate) const KAFKA_SASL: &str = "sasl";

pub(crate) const KAFKA_SASL_USERNAME: &str = "sasl_username";

pub(crate) const KAFKA_SASL_PASSWORD: &str = "sasl_password";

pub(crate) const KAFKA_SASL_MECHANISM: &str = "sasl_mechanism";

pub(crate) const KAFKA_CLIENT_TLS_CERT: &str = "client_tls_cert";

pub(crate) const KAFKA_CLIENT_TLS_KEY: &str = "client_tls_key";

pub(crate) const KAFKA_VERSION: &str = "version";

pub(crate) const KAFKA_BATCH_SIZE: &str = "batch_size";

pub(crate) const KAFKA_BATCH_COMMIT_TIMEOUT: &str = "batch_commit_timeout";

pub(crate) const KAFKA_COMPRESSION_CODEC: &str = "compression_codec";

pub(crate) const KAFKA_COMPRESSION_LEVEL: &str = "compression_level";

pub(crate) const ENV_KAFKA_ENABLE: &str = "S3LITE_NOTIFY_KAFKA_ENABLE";

pub(crate) const ENV_KAFKA_BROKERS: &str = "S3LITE_NOTIFY_KAFKA_BROKERS";

pub(crate) const ENV_KAFKA_TOPIC: &str = "S3LITE_NOTIFY_KAFKA_TOPIC";

pub(crate) const ENV_KAFKA_QUEUE_DIR: &str = "S3LITE_NOTIFY_KAFKA_QUEUE_DIR";

pub(crate) const ENV_KAFKA_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_KAFKA_QUEUE_LIMIT";

pub(crate) const ENV_KAFKA_TLS: &str = "S3LITE_NOTIFY_KAFKA_TLS";

pub(crate) const ENV_KAFKA_TLS_SKIP_VERIFY: &str = "S3LITE_NOTIFY_KAFKA_TLS_SKIP_VERIFY";

pub(crate) const ENV_KAFKA_TLS_CLIENT_AUTH: &str = "S3LITE_NOTIFY_KAFKA_TLS_CLIENT_AUTH";

pub(crate) const ENV_KAFKA_SASL_ENABLE: &str = "S3LITE_NOTIFY_KAFKA_SASL";

pub(crate) const ENV_KAFKA_SASL_USERNAME: &str = "S3LITE_NOTIFY_KAFKA_SASL_USERNAME";

pub(crate) const ENV_KAFKA_SASL_PASSWORD: &str = "S3LITE_NOTIFY_KAFKA_SASL_PASSWORD";

pub(crate) const ENV_KAFKA_SASL_MECHANISM: &str = "S3LITE_NOTIFY_KAFKA_SASL_MECHANISM";

pub(crate) const ENV_KAFKA_CLIENT_TLS_CERT: &str = "S3LITE_NOTIFY_KAFKA_CLIENT_TLS_CERT";

pub(crate) const ENV_KAFKA_CLIENT_TLS_KEY: &str = "S3LITE_NOTIFY_KAFKA_CLIENT_TLS_KEY";

pub(crate) const ENV_KAFKA_VERSION: &str = "S3LITE_NOTIFY_KAFKA_VERSION";

pub(crate) const ENV_KAFKA_BATCH_SIZE: &str = "S3LITE_NOTIFY_KAFKA_BATCH_SIZE";

pub(crate) const ENV_KAFKA_BATCH_COMMIT_TIMEOUT: &str = "S3LITE_NOTIFY_KAFKA_BATCH_COMMIT_TIMEOUT";

pub(crate) const ENV_KAFKA_PRODUCER_COMPRESSION_CODEC: &str = "S3LITE_NOTIFY_KAFKA_PRODUCER_COMPRESSION_CODEC";

pub(crate) const ENV_KAFKA_PRODUCER_COMPRESSION_LEVEL: &str = "S3LITE_NOTIFY_KAFKA_PRODUCER_COMPRESSION_LEVEL";
