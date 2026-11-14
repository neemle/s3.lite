//! PORT OF go-src/internal/config/notify/config.go (69 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::event::target;

// Config - notification target configuration structure, holds
// information about various notification targets.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    #[serde(rename = "amqp")]
    pub AMQP: HashMap<String, target::AMQPArgs>,
    #[serde(rename = "elasticsearch")]
    pub Elasticsearch: HashMap<String, target::ElasticsearchArgs>,
    #[serde(rename = "kafka")]
    pub Kafka: HashMap<String, target::KafkaArgs>,
    #[serde(rename = "mqtt")]
    pub MQTT: HashMap<String, target::MQTTArgs>,
    #[serde(rename = "mysql")]
    pub MySQL: HashMap<String, target::MySQLArgs>,
    #[serde(rename = "nats")]
    pub NATS: HashMap<String, target::NATSArgs>,
    #[serde(rename = "nsq")]
    pub NSQ: HashMap<String, target::NSQArgs>,
    #[serde(rename = "postgresql")]
    pub PostgreSQL: HashMap<String, target::PostgreSQLArgs>,
    #[serde(rename = "redis")]
    pub Redis: HashMap<String, target::RedisArgs>,
    #[serde(rename = "webhook")]
    pub Webhook: HashMap<String, target::WebhookArgs>,
}

pub const defaultTarget: &str = "1";

// NewConfig - initialize notification config.
pub fn NewConfig() -> Config {
    // Make sure to initialize notification targets
    let mut cfg = Config {
        NSQ: HashMap::new(),
        AMQP: HashMap::new(),
        MQTT: HashMap::new(),
        NATS: HashMap::new(),
        Redis: HashMap::new(),
        MySQL: HashMap::new(),
        Kafka: HashMap::new(),
        Webhook: HashMap::new(),
        PostgreSQL: HashMap::new(),
        Elasticsearch: HashMap::new(),
    };
    cfg.NSQ.insert(defaultTarget.to_string(), target::NSQArgs::default());
    cfg.AMQP.insert(defaultTarget.to_string(), target::AMQPArgs::default());
    cfg.MQTT.insert(defaultTarget.to_string(), target::MQTTArgs::default());
    cfg.NATS.insert(defaultTarget.to_string(), target::NATSArgs::default());
    cfg.Redis.insert(defaultTarget.to_string(), target::RedisArgs::default());
    cfg.MySQL.insert(defaultTarget.to_string(), target::MySQLArgs::default());
    cfg.Kafka.insert(defaultTarget.to_string(), target::KafkaArgs::default());
    cfg.Webhook.insert(defaultTarget.to_string(), target::WebhookArgs::default());
    cfg.PostgreSQL.insert(defaultTarget.to_string(), target::PostgreSQLArgs::default());
    cfg.Elasticsearch.insert(defaultTarget.to_string(), target::ElasticsearchArgs::default());
    cfg
}
