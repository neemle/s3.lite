//! PORT OF go-src/internal/config/notify/config.go (69 lines)
#![warn(unused_must_use)]
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;

use crate::internal::event::target;

// Config - notification target configuration structure, holds
// information about various notification targets.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "amqp")]
    pub amqp: HashMap<String, target::AMQPArgs>,
    #[serde(rename = "elasticsearch")]
    pub elasticsearch: HashMap<String, target::ElasticsearchArgs>,
    #[serde(rename = "kafka")]
    pub kafka: HashMap<String, target::KafkaArgs>,
    #[serde(rename = "mqtt")]
    pub mqtt: HashMap<String, target::MQTTArgs>,
    #[serde(rename = "mysql")]
    pub my_sql: HashMap<String, target::MySQLArgs>,
    #[serde(rename = "nats")]
    pub nats: HashMap<String, target::NATSArgs>,
    #[serde(rename = "nsq")]
    pub nsq: HashMap<String, target::NSQArgs>,
    #[serde(rename = "postgresql")]
    pub postgre_sql: HashMap<String, target::PostgreSQLArgs>,
    #[serde(rename = "redis")]
    pub redis: HashMap<String, target::RedisArgs>,
    #[serde(rename = "webhook")]
    pub webhook: HashMap<String, target::WebhookArgs>,
}

pub(crate) const DEFAULT_TARGET: &str = "1";

// NewConfig - initialize notification config.
pub fn new_config() -> Config {
    // Make sure to initialize notification targets
    let mut cfg = Config {
        nsq: HashMap::new(),
        amqp: HashMap::new(),
        mqtt: HashMap::new(),
        nats: HashMap::new(),
        redis: HashMap::new(),
        my_sql: HashMap::new(),
        kafka: HashMap::new(),
        webhook: HashMap::new(),
        postgre_sql: HashMap::new(),
        elasticsearch: HashMap::new(),
    };
    cfg.nsq.insert(DEFAULT_TARGET.to_string(), target::NSQArgs::default());
    cfg.amqp.insert(DEFAULT_TARGET.to_string(), target::AMQPArgs::default());
    cfg.mqtt.insert(DEFAULT_TARGET.to_string(), target::MQTTArgs::default());
    cfg.nats.insert(DEFAULT_TARGET.to_string(), target::NATSArgs::default());
    cfg.redis.insert(DEFAULT_TARGET.to_string(), target::RedisArgs::default());
    cfg.my_sql.insert(DEFAULT_TARGET.to_string(), target::MySQLArgs::default());
    cfg.kafka.insert(DEFAULT_TARGET.to_string(), target::KafkaArgs::default());
    cfg.webhook.insert(DEFAULT_TARGET.to_string(), target::WebhookArgs::default());
    cfg.postgre_sql.insert(DEFAULT_TARGET.to_string(), target::PostgreSQLArgs::default());
    cfg.elasticsearch.insert(DEFAULT_TARGET.to_string(), target::ElasticsearchArgs::default());
    cfg
}
