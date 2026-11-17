//! PORT OF go-src/internal/config/notify/help.go (740 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS};
use crate::internal::event::target;

pub const formatComment: &str = r#"'namespace' reflects current bucket/object list and 'access' reflects a journal of object operations, defaults to 'namespace'"#;
pub const queueDirComment: &str = r#"staging dir for undelivered messages e.g. '/home/events'"#;
pub const queueLimitComment: &str = r#"maximum limit for undelivered messages, defaults to '100000'"#;

// Helper standing in for the Go composite literal `config.HelpKV{Key:..., Description:..., Optional:..., Type:..., Sensitive:..., Secret:...}`.
fn HKV(Key: &str, Description: &str, Optional: bool, Type: &str, Sensitive: bool, Secret: bool) -> HelpKV {
    HelpKV {
        Key: Key.to_string(),
        Description: Description.to_string(),
        Optional,
        Type: Type.to_string(),
        Sensitive,
        Secret,
        ..Default::default()
    }
}

// Help template inputs for all notification targets
pub static HelpWebhook: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::WebhookEndpoint, "webhook server endpoint e.g. http://localhost:8080/minio/events", false, "url", true, false),
        HKV(target::WebhookAuthToken, "opaque string or JWT authorization token", true, "string", true, true),
        HKV(target::WebhookQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::WebhookQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
        HKV(target::WebhookClientCert, "client cert for Webhook mTLS auth", true, "string", true, false),
        HKV(target::WebhookClientKey, "client cert key for Webhook mTLS auth", true, "string", true, false),
    ])
});

pub static HelpAMQP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::AmqpURL, "AMQP server endpoint e.g. `amqp://myuser:mypassword@localhost:5672`", false, "url", true, false),
        HKV(target::AmqpExchange, "name of the AMQP exchange", true, "string", false, false),
        HKV(target::AmqpExchangeType, "AMQP exchange type", true, "string", false, false),
        HKV(target::AmqpRoutingKey, "routing key for publishing", true, "string", true, false),
        HKV(target::AmqpMandatory, "quietly ignore undelivered messages when set to 'off', default is 'on'", true, "on|off", false, false),
        HKV(target::AmqpImmediate, "return messages that cannot be delivered to a consumer straight away when set to 'on', default is 'off'", true, "on|off", false, false),
        HKV(target::AmqpDurable, "persist queue across broker restarts when set to 'on', default is 'off'", true, "on|off", false, false),
        HKV(target::AmqpNoWait, "non-blocking message delivery when set to 'on', default is 'off'", true, "on|off", false, false),
        HKV(target::AmqpInternal, "set to 'on' for exchange to be not used directly by publishers, but only when bound to other exchanges", true, "on|off", false, false),
        HKV(target::AmqpAutoDeleted, "auto delete queue when set to 'on', when there are no consumers", true, "on|off", false, false),
        HKV(target::AmqpDeliveryMode, "set to '1' for non-persistent or '2' for persistent queue", true, "number", false, false),
        HKV(target::AmqpPublisherConfirms, "enable consumer acknowledgement and publisher confirms, use this along with queue_dir for guaranteed delivery of all events", true, "on|off", false, false),
        HKV(target::AmqpQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::AmqpQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});

pub static HelpKafka: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::KafkaBrokers, "comma separated list of Kafka broker addresses", false, "csv", false, false),
        HKV(target::KafkaTopic, "Kafka topic used for bucket notifications", true, "string", false, false),
        HKV(target::KafkaSASLUsername, "username for SASL/PLAIN or SASL/SCRAM authentication", true, "string", true, false),
        HKV(target::KafkaSASLPassword, "password for SASL/PLAIN or SASL/SCRAM authentication", true, "string", true, true),
        HKV(target::KafkaSASLMechanism, "sasl authentication mechanism, default 'plain'", true, "string", false, false),
        HKV(target::KafkaTLSClientAuth, "clientAuth determines the Kafka server's policy for TLS client auth", true, "string", false, false),
        HKV(target::KafkaSASL, "set to 'on' to enable SASL authentication", true, "on|off", false, false),
        HKV(target::KafkaTLS, "set to 'on' to enable TLS", true, "on|off", false, false),
        HKV(target::KafkaTLSSkipVerify, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", false, false),
        HKV(target::KafkaClientTLSCert, "path to client certificate for mTLS auth", true, "path", true, false),
        HKV(target::KafkaClientTLSKey, "path to client key for mTLS auth", true, "path", true, false),
        HKV(target::KafkaQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::KafkaQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(target::KafkaVersion, "specify the version of the Kafka cluster", true, "string", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
        HKV(target::KafkaCompressionCodec, "specify compression_codec of the Kafka cluster", true, "none|snappy|gzip|lz4|zstd", false, false),
        HKV(target::KafkaCompressionLevel, "specify compression level of the Kafka cluster", true, "number", false, false),
        HKV(target::KafkaBatchSize, "batch size of the events; used only when queue_dir is set", true, "number", false, false),
        HKV(target::KafkaBatchCommitTimeout, "commit timeout set for the batch; used only when batch_size > 1", true, "duration", false, false),
    ])
});

pub static HelpMQTT: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::MqttBroker, "MQTT server endpoint e.g. `tcp://localhost:1883`", false, "uri", true, false),
        HKV(target::MqttTopic, "name of the MQTT topic to publish", false, "string", false, false),
        HKV(target::MqttUsername, "MQTT username", true, "string", true, false),
        HKV(target::MqttPassword, "MQTT password", true, "string", true, true),
        HKV(target::MqttQoS, "set the quality of service priority, defaults to '0'", true, "number", false, false),
        HKV(target::MqttKeepAliveInterval, "keep-alive interval for MQTT connections in s,m,h,d", true, "duration", false, false),
        HKV(target::MqttReconnectInterval, "reconnect interval for MQTT connections in s,m,h,d", true, "duration", false, false),
        HKV(target::MqttQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::MqttQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});

pub static HelpPostgres: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::PostgresConnectionString, r#"Postgres server connection-string e.g. "host=localhost port=5432 dbname=minio_events user=postgres password=password sslmode=disable""#, false, "string", true, false),
        HKV(target::PostgresTable, "DB table name to store/update events, table is auto-created", false, "string", false, false),
        HKV(target::PostgresFormat, formatComment, false, "namespace*|access", false, false),
        HKV(target::PostgresQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::PostgresQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
        HKV(target::PostgresMaxOpenConnections, "To set the maximum number of open connections to the database. The value is set to `2` by default.", true, "number", false, false),
    ])
});

pub static HelpMySQL: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::MySQLDSNString, r#"MySQL data-source-name connection string e.g. "<user>:<password>@tcp(<host>:<port>)/<database>""#, true, "string", true, false),
        HKV(target::MySQLTable, "DB table name to store/update events, table is auto-created", false, "string", false, false),
        HKV(target::MySQLFormat, formatComment, false, "namespace*|access", false, false),
        HKV(target::MySQLQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::MySQLQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
        HKV(target::MySQLMaxOpenConnections, "To set the maximum number of open connections to the database. The value is set to `2` by default.", true, "number", false, false),
    ])
});

pub static HelpNATS: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::NATSAddress, "NATS server address e.g. '0.0.0.0:4222'", false, "address", true, false),
        HKV(target::NATSSubject, "NATS subscription subject", false, "string", false, false),
        HKV(target::NATSUsername, "NATS username", true, "string", true, false),
        HKV(target::NATSUserCredentials, "path to NATS user credentials (.creds) file for JWT auth", true, "string", true, false),
        HKV(target::NATSPassword, "NATS password", true, "string", true, true),
        HKV(target::NATSToken, "NATS token", true, "string", true, true),
        HKV(target::NATSNKeySeed, "path to NATS NKey seed file", true, "string", true, false),
        HKV(target::NATSTLS, "set to 'on' to enable TLS", true, "on|off", false, false),
        HKV(target::NATSTLSSkipVerify, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", false, false),
        HKV(target::NATSTLSHandshakeFirst, "set to 'on' to perform TLS handshake before waiting for server INFO", true, "on|off", false, false),
        HKV(target::NATSPingInterval, "client ping commands interval in s,m,h,d. Disabled by default", true, "duration", false, false),
        HKV(target::NATSCertAuthority, "path to certificate chain of the target NATS server", true, "string", true, false),
        HKV(target::NATSClientCert, "client cert for NATS mTLS auth", true, "string", true, false),
        HKV(target::NATSClientKey, "client cert key for NATS mTLS auth", true, "string", true, false),
        HKV(target::NATSJetStream, "enable JetStream support", true, "on|off", false, false),
        HKV(target::NATSQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::NATSQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(target::NATSStreaming, "[DEPRECATED] set to 'on', to use streaming NATS server", true, "on|off", false, false),
        HKV(target::NATSStreamingAsync, "[DEPRECATED] set to 'on', to enable asynchronous publish", true, "on|off", false, false),
        HKV(target::NATSStreamingMaxPubAcksInFlight, "[DEPRECATED] number of messages to publish without waiting for ACKs", true, "number", false, false),
        HKV(target::NATSStreamingClusterID, "[DEPRECATED] unique ID for NATS streaming cluster", true, "string", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});

pub static HelpNSQ: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::NSQAddress, "NSQ server address e.g. '127.0.0.1:4150'", false, "address", true, false),
        HKV(target::NSQTopic, "NSQ topic", false, "string", false, false),
        HKV(target::NSQTLS, "set to 'on' to enable TLS", true, "on|off", false, false),
        HKV(target::NSQTLSSkipVerify, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", false, false),
        HKV(target::NSQQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::NSQQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});

pub static HelpES: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::ElasticURL, "Elasticsearch server's address, with optional authentication info", false, "url", true, false),
        HKV(target::ElasticIndex, r#"Elasticsearch index to store/update events, index is auto-created"#, false, "string", false, false),
        HKV(target::ElasticFormat, formatComment, false, "namespace*|access", false, false),
        HKV(target::ElasticQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::ElasticQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(target::ElasticUsername, "username for Elasticsearch basic-auth", true, "string", true, false),
        HKV(target::ElasticPassword, "password for Elasticsearch basic-auth", true, "string", true, true),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});

pub static HelpRedis: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        HKV(target::RedisAddress, "Redis server's address. For example: `localhost:6379`", false, "address", true, false),
        HKV(target::RedisKey, "Redis key to store/update events, key is auto-created", false, "string", true, false),
        HKV(target::RedisFormat, formatComment, false, "namespace*|access", false, false),
        HKV(target::RedisPassword, "Redis server password", true, "string", true, true),
        HKV(target::RedisUser, "Redis server user for the auth", true, "string", false, false),
        HKV(target::RedisQueueDir, queueDirComment, true, "path", false, false),
        HKV(target::RedisQueueLimit, queueLimitComment, true, "number", false, false),
        HKV(config::Comment, config::DefaultComment, true, "sentence", false, false),
    ])
});
