use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::{deliver_stored, log_message};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

// TODO(port): github.com/eclipse/paho.mqtt.golang -> `rumqttc` crate (sync Client + a connection-driver thread).

pub(crate) const RECONNECT_INTERVAL: Duration = Duration::from_secs(5);

pub const STORE_PREFIX: &str = "minio";

// MQTT input constants
pub(crate) const MQTT_BROKER: &str = "broker";

pub(crate) const MQTT_TOPIC: &str = "topic";

pub(crate) const MQTT_QO_S: &str = "qos";

pub(crate) const MQTT_USERNAME: &str = "username";

pub(crate) const MQTT_PASSWORD: &str = "password";

pub(crate) const MQTT_RECONNECT_INTERVAL: &str = "reconnect_interval";

pub(crate) const MQTT_KEEP_ALIVE_INTERVAL: &str = "keep_alive_interval";

pub(crate) const MQTT_QUEUE_DIR: &str = "queue_dir";

pub(crate) const MQTT_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const ENV_MQTT_ENABLE: &str = "S3LITE_NOTIFY_MQTT_ENABLE";

pub(crate) const ENV_MQTT_BROKER: &str = "S3LITE_NOTIFY_MQTT_BROKER";

pub(crate) const ENV_MQTT_TOPIC: &str = "S3LITE_NOTIFY_MQTT_TOPIC";

pub(crate) const ENV_MQTT_QO_S: &str = "S3LITE_NOTIFY_MQTT_QOS";

pub(crate) const ENV_MQTT_USERNAME: &str = "S3LITE_NOTIFY_MQTT_USERNAME";

pub(crate) const ENV_MQTT_PASSWORD: &str = "S3LITE_NOTIFY_MQTT_PASSWORD";

pub(crate) const ENV_MQTT_RECONNECT_INTERVAL: &str = "S3LITE_NOTIFY_MQTT_RECONNECT_INTERVAL";

pub(crate) const ENV_MQTT_KEEP_ALIVE_INTERVAL: &str = "S3LITE_NOTIFY_MQTT_KEEP_ALIVE_INTERVAL";

pub(crate) const ENV_MQTT_QUEUE_DIR: &str = "S3LITE_NOTIFY_MQTT_QUEUE_DIR";

pub(crate) const ENV_MQTT_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_MQTT_QUEUE_LIMIT";
