use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::format::EventFormat;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, not_connected_if_down};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use base64::Engine;
use highway::HighwayHash;
use std::collections::HashMap;
use crate::internal::event::target::json_bytes;

// Elastic constants
pub(crate) const ELASTIC_FORMAT: &str = "format";

pub(crate) const ELASTIC_URL: &str = "url";

pub(crate) const ELASTIC_INDEX: &str = "index";

pub(crate) const ELASTIC_QUEUE_DIR: &str = "queue_dir";

pub(crate) const ELASTIC_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const ELASTIC_USERNAME: &str = "username";

pub(crate) const ELASTIC_PASSWORD: &str = "password";

pub(crate) const ENV_ELASTIC_ENABLE: &str = "S3LITE_NOTIFY_ELASTICSEARCH_ENABLE";

pub(crate) const ENV_ELASTIC_FORMAT: &str = "S3LITE_NOTIFY_ELASTICSEARCH_FORMAT";

pub(crate) const ENV_ELASTIC_URL: &str = "S3LITE_NOTIFY_ELASTICSEARCH_URL";

pub(crate) const ENV_ELASTIC_INDEX: &str = "S3LITE_NOTIFY_ELASTICSEARCH_INDEX";

pub(crate) const ENV_ELASTIC_QUEUE_DIR: &str = "S3LITE_NOTIFY_ELASTICSEARCH_QUEUE_DIR";

pub(crate) const ENV_ELASTIC_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_ELASTICSEARCH_QUEUE_LIMIT";

pub(crate) const ENV_ELASTIC_USERNAME: &str = "S3LITE_NOTIFY_ELASTICSEARCH_USERNAME";

pub(crate) const ENV_ELASTIC_PASSWORD: &str = "S3LITE_NOTIFY_ELASTICSEARCH_PASSWORD";

// ESSupportStatus is a typed string representing the support status for
// Elasticsearch
/// Servers older than this major version are refused.
pub(super) const OLDEST_SUPPORTED_MAJOR_VERSION: i64 = 7;

pub static MAGIC_HIGHWAY_HASH256_KEY: [u8; 32] = *b"\x4b\xe7\x34\xfa\x8e\x23\x8a\xcd\x26\x3e\x83\xe6\xbb\x96\x85\x52\x04\x0f\x93\x5d\xa3\x9f\x44\x14\x97\xe0\x9d\x13\x22\xde\x36\xa0";
