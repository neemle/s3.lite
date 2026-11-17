//! PORT OF go-src/internal/config/notify/help.go (740 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS};
use crate::internal::event::target;

pub const formatComment: &str = r#"'namespace' reflects current bucket/object list and 'access' reflects a journal of object operations, defaults to 'namespace'"#;
pub const queueDirComment: &str = r#"staging dir for undelivered messages e.g. '/home/events'"#;
pub const queueLimitComment: &str = r#"maximum limit for undelivered messages, defaults to '100000'"#;

// How much of a setting the help output may reveal.
#[derive(Clone, Copy)]
enum Visibility {
    Plain,
    Sensitive,
    Secret,
}
use Visibility::{Plain, Secret, Sensitive};

// Helper standing in for the Go composite literal `config.HelpKV{Key:..., Description:..., Optional:..., Type:..., Sensitive:..., Secret:...}`.
fn HKV(Key: &str, Description: &str, Optional: bool, Type: &str, visibility: Visibility) -> HelpKV {
    HelpKV {
        Key: Key.to_string(),
        Description: Description.to_string(),
        Optional,
        Type: Type.to_string(),
        Sensitive: matches!(visibility, Sensitive | Secret),
        Secret: matches!(visibility, Secret),
        ..Default::default()
    }
}

// Help template inputs for all notification targets
pub static HelpWebhook: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::WebhookEndpoint, "webhook server endpoint e.g. http://localhost:8080/minio/events", false, "url", Sensitive),
        HKV(target::WebhookAuthToken, "opaque string or JWT authorization token", true, "string", Secret),
        HKV(target::WebhookQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::WebhookQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
        HKV(target::WebhookClientCert, "client cert for Webhook mTLS auth", true, "string", Sensitive),
        HKV(target::WebhookClientKey, "client cert key for Webhook mTLS auth", true, "string", Sensitive),
    ])
});

pub static HelpAMQP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::AmqpURL, "AMQP server endpoint e.g. `amqp://myuser:mypassword@localhost:5672`", false, "url", Sensitive),
        HKV(target::AmqpExchange, "name of the AMQP exchange", true, "string", Plain),
        HKV(target::AmqpExchangeType, "AMQP exchange type", true, "string", Plain),
        HKV(target::AmqpRoutingKey, "routing key for publishing", true, "string", Sensitive),
        HKV(target::AmqpMandatory, "quietly ignore undelivered messages when set to 'off', default is 'on'", true, "on|off", Plain),
        HKV(target::AmqpImmediate, "return messages that cannot be delivered to a consumer straight away when set to 'on', default is 'off'", true, "on|off", Plain),
        HKV(target::AmqpDurable, "persist queue across broker restarts when set to 'on', default is 'off'", true, "on|off", Plain),
        HKV(target::AmqpNoWait, "non-blocking message delivery when set to 'on', default is 'off'", true, "on|off", Plain),
        HKV(target::AmqpInternal, "set to 'on' for exchange to be not used directly by publishers, but only when bound to other exchanges", true, "on|off", Plain),
        HKV(target::AmqpAutoDeleted, "auto delete queue when set to 'on', when there are no consumers", true, "on|off", Plain),
        HKV(target::AmqpDeliveryMode, "set to '1' for non-persistent or '2' for persistent queue", true, "number", Plain),
        HKV(target::AmqpPublisherConfirms, "enable consumer acknowledgement and publisher confirms, use this along with queue_dir for guaranteed delivery of all events", true, "on|off", Plain),
        HKV(target::AmqpQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::AmqpQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
    ])
});

pub static HelpKafka: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::KafkaBrokers, "comma separated list of Kafka broker addresses", false, "csv", Plain),
        HKV(target::KafkaTopic, "Kafka topic used for bucket notifications", true, "string", Plain),
        HKV(target::KafkaSASLUsername, "username for SASL/PLAIN or SASL/SCRAM authentication", true, "string", Sensitive),
        HKV(target::KafkaSASLPassword, "password for SASL/PLAIN or SASL/SCRAM authentication", true, "string", Secret),
        HKV(target::KafkaSASLMechanism, "sasl authentication mechanism, default 'plain'", true, "string", Plain),
        HKV(target::KafkaTLSClientAuth, "clientAuth determines the Kafka server's policy for TLS client auth", true, "string", Plain),
        HKV(target::KafkaSASL, "set to 'on' to enable SASL authentication", true, "on|off", Plain),
        HKV(target::KafkaTLS, "set to 'on' to enable TLS", true, "on|off", Plain),
        HKV(target::KafkaTLSSkipVerify, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", Plain),
        HKV(target::KafkaClientTLSCert, "path to client certificate for mTLS auth", true, "path", Sensitive),
        HKV(target::KafkaClientTLSKey, "path to client key for mTLS auth", true, "path", Sensitive),
        HKV(target::KafkaQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::KafkaQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(target::KafkaVersion, "specify the version of the Kafka cluster", true, "string", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
        HKV(target::KafkaCompressionCodec, "specify compression_codec of the Kafka cluster", true, "none|snappy|gzip|lz4|zstd", Plain),
        HKV(target::KafkaCompressionLevel, "specify compression level of the Kafka cluster", true, "number", Plain),
        HKV(target::KafkaBatchSize, "batch size of the events; used only when queue_dir is set", true, "number", Plain),
        HKV(target::KafkaBatchCommitTimeout, "commit timeout set for the batch; used only when batch_size > 1", true, "duration", Plain),
    ])
});

pub static HelpMQTT: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::MqttBroker, "MQTT server endpoint e.g. `tcp://localhost:1883`", false, "uri", Sensitive),
        HKV(target::MqttTopic, "name of the MQTT topic to publish", false, "string", Plain),
        HKV(target::MqttUsername, "MQTT username", true, "string", Sensitive),
        HKV(target::MqttPassword, "MQTT password", true, "string", Secret),
        HKV(target::MqttQoS, "set the quality of service priority, defaults to '0'", true, "number", Plain),
        HKV(target::MqttKeepAliveInterval, "keep-alive interval for MQTT connections in s,m,h,d", true, "duration", Plain),
        HKV(target::MqttReconnectInterval, "reconnect interval for MQTT connections in s,m,h,d", true, "duration", Plain),
        HKV(target::MqttQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::MqttQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
    ])
});

pub static HelpPostgres: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::PostgresConnectionString, r#"Postgres server connection-string e.g. "host=localhost port=5432 dbname=minio_events user=postgres password=password sslmode=disable""#, false, "string", Sensitive),
        HKV(target::PostgresTable, "DB table name to store/update events, table is auto-created", false, "string", Plain),
        HKV(target::PostgresFormat, formatComment, false, "namespace*|access", Plain),
        HKV(target::PostgresQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::PostgresQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
        HKV(target::PostgresMaxOpenConnections, "To set the maximum number of open connections to the database. The value is set to `2` by default.", true, "number", Plain),
    ])
});

pub static HelpMySQL: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::MySQLDSNString, r#"MySQL data-source-name connection string e.g. "<user>:<password>@tcp(<host>:<port>)/<database>""#, true, "string", Sensitive),
        HKV(target::MySQLTable, "DB table name to store/update events, table is auto-created", false, "string", Plain),
        HKV(target::MySQLFormat, formatComment, false, "namespace*|access", Plain),
        HKV(target::MySQLQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::MySQLQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
        HKV(target::MySQLMaxOpenConnections, "To set the maximum number of open connections to the database. The value is set to `2` by default.", true, "number", Plain),
    ])
});

pub static HelpNATS: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::NATSAddress, "NATS server address e.g. '0.0.0.0:4222'", false, "address", Sensitive),
        HKV(target::NATSSubject, "NATS subscription subject", false, "string", Plain),
        HKV(target::NATSUsername, "NATS username", true, "string", Sensitive),
        HKV(target::NATSUserCredentials, "path to NATS user credentials (.creds) file for JWT auth", true, "string", Sensitive),
        HKV(target::NATSPassword, "NATS password", true, "string", Secret),
        HKV(target::NATSToken, "NATS token", true, "string", Secret),
        HKV(target::NATSNKeySeed, "path to NATS NKey seed file", true, "string", Sensitive),
        HKV(target::NATSTLS, "set to 'on' to enable TLS", true, "on|off", Plain),
        HKV(target::NATSTLSSkipVerify, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", Plain),
        HKV(target::NATSTLSHandshakeFirst, "set to 'on' to perform TLS handshake before waiting for server INFO", true, "on|off", Plain),
        HKV(target::NATSPingInterval, "client ping commands interval in s,m,h,d. Disabled by default", true, "duration", Plain),
        HKV(target::NATSCertAuthority, "path to certificate chain of the target NATS server", true, "string", Sensitive),
        HKV(target::NATSClientCert, "client cert for NATS mTLS auth", true, "string", Sensitive),
        HKV(target::NATSClientKey, "client cert key for NATS mTLS auth", true, "string", Sensitive),
        HKV(target::NATSJetStream, "enable JetStream support", true, "on|off", Plain),
        HKV(target::NATSQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::NATSQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(target::NATSStreaming, "[DEPRECATED] set to 'on', to use streaming NATS server", true, "on|off", Plain),
        HKV(target::NATSStreamingAsync, "[DEPRECATED] set to 'on', to enable asynchronous publish", true, "on|off", Plain),
        HKV(target::NATSStreamingMaxPubAcksInFlight, "[DEPRECATED] number of messages to publish without waiting for ACKs", true, "number", Plain),
        HKV(target::NATSStreamingClusterID, "[DEPRECATED] unique ID for NATS streaming cluster", true, "string", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
    ])
});

pub static HelpNSQ: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::NSQAddress, "NSQ server address e.g. '127.0.0.1:4150'", false, "address", Sensitive),
        HKV(target::NSQTopic, "NSQ topic", false, "string", Plain),
        HKV(target::NSQTLS, "set to 'on' to enable TLS", true, "on|off", Plain),
        HKV(target::NSQTLSSkipVerify, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", Plain),
        HKV(target::NSQQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::NSQQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
    ])
});

pub static HelpES: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::ElasticURL, "Elasticsearch server's address, with optional authentication info", false, "url", Sensitive),
        HKV(target::ElasticIndex, r#"Elasticsearch index to store/update events, index is auto-created"#, false, "string", Plain),
        HKV(target::ElasticFormat, formatComment, false, "namespace*|access", Plain),
        HKV(target::ElasticQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::ElasticQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(target::ElasticUsername, "username for Elasticsearch basic-auth", true, "string", Sensitive),
        HKV(target::ElasticPassword, "password for Elasticsearch basic-auth", true, "string", Secret),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
    ])
});

pub static HelpRedis: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::RedisAddress, "Redis server's address. For example: `localhost:6379`", false, "address", Sensitive),
        HKV(target::RedisKey, "Redis key to store/update events, key is auto-created", false, "string", Sensitive),
        HKV(target::RedisFormat, formatComment, false, "namespace*|access", Plain),
        HKV(target::RedisPassword, "Redis server password", true, "string", Secret),
        HKV(target::RedisUser, "Redis server user for the auth", true, "string", Plain),
        HKV(target::RedisQueueDir, queueDirComment, true, "path", Plain),
        HKV(target::RedisQueueLimit, queueLimitComment, true, "number", Plain),
        HKV(config::Comment, config::DefaultComment, true, "sentence", Plain),
    ])
});
