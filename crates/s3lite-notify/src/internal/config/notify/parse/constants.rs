use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use s3lite_ctx::Ctx;
use tokio_util::sync::CancellationToken;
use crate::internal::{config, event, logger};
use crate::internal::config::{KV, KVS};
use crate::internal::event::target;
use crate::pkg::env;
use crate::internal::config::notify::parse::targets_kafka::k_vp;

pub(crate) const FORMAT_NAMESPACE: &str = "namespace";

pub(crate) const LOG_SUBSYS: &str = "notify";

// DefaultNotificationKVS - default notification list of kvs.
pub static DEFAULT_NOTIFICATION_KVS: LazyLock<HashMap<String, KVS>> = LazyLock::new(|| {
    let mut map = HashMap::new();
    map.insert(config::NOTIFY_AMQP_SUB_SYS.to_string(), DEFAULT_AMQPKVS.clone());
    map.insert(config::NOTIFY_KAFKA_SUB_SYS.to_string(), DEFAULT_KAFKA_KVS.clone());
    map.insert(config::NOTIFY_MQTT_SUB_SYS.to_string(), DEFAULT_MQTTKVS.clone());
    map.insert(config::NOTIFY_MY_SQL_SUB_SYS.to_string(), DEFAULT_MY_SQLKVS.clone());
    map.insert(config::NOTIFY_NATS_SUB_SYS.to_string(), DEFAULT_NATSKVS.clone());
    map.insert(config::NOTIFY_NSQ_SUB_SYS.to_string(), DEFAULT_NSQKVS.clone());
    map.insert(config::NOTIFY_POSTGRES_SUB_SYS.to_string(), DEFAULT_POSTGRES_KVS.clone());
    map.insert(config::NOTIFY_REDIS_SUB_SYS.to_string(), DEFAULT_REDIS_KVS.clone());
    map.insert(config::NOTIFY_WEBHOOK_SUB_SYS.to_string(), DEFAULT_WEBHOOK_KVS.clone());
    map.insert(config::NOTIFY_ES_SUB_SYS.to_string(), DEFAULT_ESKVS.clone());
    map
});

// legacyNATSUserCredentialsKey is the NATS user credentials env var name, which
// pre-fix migration code wrote into the config store as if it were a config
// key. It is tolerated so that already-migrated stores keep loading; the proper
// user_credentials key takes precedence when both are present.
//
// Spelled as a literal on purpose: it names what is already written on disk, so
// it must not follow any later rename of target.EnvNATSUserCredentials.
//
// The tolerance below relies on config.CheckValidKeys, the free function, whose
// variadic deprecatedKeys means "accept these anyway". The same-named method
// config.Config.CheckValidKeys takes deprecatedKeys with the opposite meaning:
// it subtracts them from the valid set, making them rejected. Switching this
// call to the method form would therefore invert the tolerance into a ban.
pub const LEGACY_NATS_USER_CREDENTIALS_KEY: &str = "S3LITE_NOTIFY_NATS_USER_CREDENTIALS";

// DefaultKafkaKVS - default KV for kafka target
pub(crate) static DEFAULT_KAFKA_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::KAFKA_TOPIC, ""),
        k_vp(target::KAFKA_BROKERS, ""),
        k_vp(target::KAFKA_SASL_USERNAME, ""),
        k_vp(target::KAFKA_SASL_PASSWORD, ""),
        k_vp(target::KAFKA_SASL_MECHANISM, "plain"),
        k_vp(target::KAFKA_CLIENT_TLS_CERT, ""),
        k_vp(target::KAFKA_CLIENT_TLS_KEY, ""),
        k_vp(target::KAFKA_TLS_CLIENT_AUTH, "0"),
        k_vp(target::KAFKA_SASL, config::ENABLE_OFF),
        k_vp(target::KAFKA_TLS, config::ENABLE_OFF),
        k_vp(target::KAFKA_TLS_SKIP_VERIFY, config::ENABLE_OFF),
        k_vp(target::KAFKA_QUEUE_LIMIT, "0"),
        k_vp(target::KAFKA_QUEUE_DIR, ""),
        k_vp(target::KAFKA_VERSION, ""),
        k_vp(target::KAFKA_BATCH_SIZE, "0"),
        k_vp(target::KAFKA_BATCH_COMMIT_TIMEOUT, "0s"),
        k_vp(target::KAFKA_COMPRESSION_CODEC, ""),
        k_vp(target::KAFKA_COMPRESSION_LEVEL, ""),
    ])
});

// DefaultMQTTKVS - default MQTT config
pub(crate) static DEFAULT_MQTTKVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::MQTT_BROKER, ""),
        k_vp(target::MQTT_TOPIC, ""),
        k_vp(target::MQTT_PASSWORD, ""),
        k_vp(target::MQTT_USERNAME, ""),
        k_vp(target::MQTT_QO_S, "0"),
        k_vp(target::MQTT_KEEP_ALIVE_INTERVAL, "0s"),
        k_vp(target::MQTT_RECONNECT_INTERVAL, "0s"),
        k_vp(target::MQTT_QUEUE_DIR, ""),
        k_vp(target::MQTT_QUEUE_LIMIT, "0"),
    ])
});

// DefaultMySQLKVS - default KV for MySQL
pub(crate) static DEFAULT_MY_SQLKVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::MY_SQL_FORMAT, FORMAT_NAMESPACE),
        k_vp(target::MY_SQLDSN_STRING, ""),
        k_vp(target::MY_SQL_TABLE, ""),
        k_vp(target::MY_SQL_QUEUE_DIR, ""),
        k_vp(target::MY_SQL_QUEUE_LIMIT, "0"),
        k_vp(target::MY_SQL_MAX_OPEN_CONNECTIONS, "2"),
    ])
});

// DefaultNATSKVS - NATS KV for nats config.
pub(crate) static DEFAULT_NATSKVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::NATS_ADDRESS, ""),
        k_vp(target::NATS_SUBJECT, ""),
        k_vp(target::NATS_USERNAME, ""),
        k_vp(target::NATS_USER_CREDENTIALS, ""),
        k_vp(target::NATS_PASSWORD, ""),
        k_vp(target::NATS_TOKEN, ""),
        k_vp(target::NATSN_KEY_SEED, ""),
        k_vp(target::NATSTLS, config::ENABLE_OFF),
        k_vp(target::NATSTLS_SKIP_VERIFY, config::ENABLE_OFF),
        k_vp(target::NATSTLS_HANDSHAKE_FIRST, config::ENABLE_OFF),
        k_vp(target::NATS_CERT_AUTHORITY, ""),
        k_vp(target::NATS_CLIENT_CERT, ""),
        k_vp(target::NATS_CLIENT_KEY, ""),
        k_vp(target::NATS_PING_INTERVAL, "0"),
        k_vp(target::NATS_JET_STREAM, config::ENABLE_OFF),
        k_vp(target::NATS_QUEUE_DIR, ""),
        k_vp(target::NATS_QUEUE_LIMIT, "0"),
    ])
});

// DefaultNSQKVS - NSQ KV for config
pub(crate) static DEFAULT_NSQKVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::NSQ_ADDRESS, ""),
        k_vp(target::NSQ_TOPIC, ""),
        k_vp(target::NSQTLS, config::ENABLE_OFF),
        k_vp(target::NSQTLS_SKIP_VERIFY, config::ENABLE_OFF),
        k_vp(target::NSQ_QUEUE_DIR, ""),
        k_vp(target::NSQ_QUEUE_LIMIT, "0"),
    ])
});

// DefaultPostgresKVS - default Postgres KV for server config.
pub(crate) static DEFAULT_POSTGRES_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::POSTGRES_FORMAT, FORMAT_NAMESPACE),
        k_vp(target::POSTGRES_CONNECTION_STRING, ""),
        k_vp(target::POSTGRES_TABLE, ""),
        k_vp(target::POSTGRES_QUEUE_DIR, ""),
        k_vp(target::POSTGRES_QUEUE_LIMIT, "0"),
        k_vp(target::POSTGRES_MAX_OPEN_CONNECTIONS, "2"),
    ])
});

// DefaultRedisKVS - default KV for redis config
pub(crate) static DEFAULT_REDIS_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::REDIS_FORMAT, FORMAT_NAMESPACE),
        k_vp(target::REDIS_ADDRESS, ""),
        k_vp(target::REDIS_KEY, ""),
        k_vp(target::REDIS_PASSWORD, ""),
        k_vp(target::REDIS_USER, ""),
        k_vp(target::REDIS_QUEUE_DIR, ""),
        k_vp(target::REDIS_QUEUE_LIMIT, "0"),
    ])
});

// DefaultWebhookKVS - default KV for webhook config
pub static DEFAULT_WEBHOOK_KVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::WEBHOOK_ENDPOINT, ""),
        k_vp(target::WEBHOOK_AUTH_TOKEN, ""),
        k_vp(target::WEBHOOK_QUEUE_LIMIT, "0"),
        k_vp(target::WEBHOOK_QUEUE_DIR, ""),
        k_vp(target::WEBHOOK_CLIENT_CERT, ""),
        k_vp(target::WEBHOOK_CLIENT_KEY, ""),
    ])
});

// DefaultESKVS - default KV config for Elasticsearch target
pub(crate) static DEFAULT_ESKVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::ELASTIC_URL, ""),
        k_vp(target::ELASTIC_FORMAT, FORMAT_NAMESPACE),
        k_vp(target::ELASTIC_INDEX, ""),
        k_vp(target::ELASTIC_QUEUE_DIR, ""),
        k_vp(target::ELASTIC_QUEUE_LIMIT, "0"),
        k_vp(target::ELASTIC_USERNAME, ""),
        k_vp(target::ELASTIC_PASSWORD, ""),
    ])
});

// DefaultAMQPKVS - default KV for AMQP config
pub(crate) static DEFAULT_AMQPKVS: LazyLock<KVS> = LazyLock::new(|| {
    KVS(vec![
        k_vp(config::ENABLE, config::ENABLE_OFF),
        k_vp(target::AMQP_URL, ""),
        k_vp(target::AMQP_EXCHANGE, ""),
        k_vp(target::AMQP_EXCHANGE_TYPE, ""),
        k_vp(target::AMQP_ROUTING_KEY, ""),
        k_vp(target::AMQP_MANDATORY, config::ENABLE_OFF),
        k_vp(target::AMQP_IMMEDIATE, config::ENABLE_OFF),
        k_vp(target::AMQP_DURABLE, config::ENABLE_OFF),
        k_vp(target::AMQP_NO_WAIT, config::ENABLE_OFF),
        k_vp(target::AMQP_INTERNAL, config::ENABLE_OFF),
        k_vp(target::AMQP_AUTO_DELETED, config::ENABLE_OFF),
        k_vp(target::AMQP_DELIVERY_MODE, "0"),
        k_vp(target::AMQP_PUBLISHER_CONFIRMS, config::ENABLE_OFF),
        k_vp(target::AMQP_QUEUE_LIMIT, "0"),
        k_vp(target::AMQP_QUEUE_DIR, ""),
    ])
});
