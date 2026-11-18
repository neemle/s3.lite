//! PORT OF go-src/internal/config/notify/help.go (740 lines)
#![warn(unused_must_use)]

use std::sync::LazyLock;

use crate::internal::config;
use crate::internal::config::{HelpKV, HelpKVS};
use crate::internal::event::target;

pub(crate) const FORMAT_COMMENT: &str = r#"'namespace' reflects current bucket/object list and 'access' reflects a journal of object operations, defaults to 'namespace'"#;
pub(crate) const QUEUE_DIR_COMMENT: &str = r#"staging dir for undelivered messages e.g. '/home/events'"#;
pub(crate) const QUEUE_LIMIT_COMMENT: &str = r#"maximum limit for undelivered messages, defaults to '100000'"#;

// How much of a setting the help output may reveal.
#[derive(Clone, Copy)]
enum Visibility {
    Plain,
    Sensitive,
    Secret,
}
use Visibility::{Plain, Secret, Sensitive};

// Helper standing in for the Go composite literal `config.HelpKV{Key:..., Description:..., Optional:..., Type:..., Sensitive:..., Secret:...}`.
fn hkv(key: &str, description: &str, optional: bool, type_: &str, visibility: Visibility) -> HelpKV {
    HelpKV {
        key: key.to_string(),
        description: description.to_string(),
        optional,
        type_: type_.to_string(),
        sensitive: matches!(visibility, Sensitive | Secret),
        secret: matches!(visibility, Secret),
        ..Default::default()
    }
}

// Help template inputs for all notification targets
pub static HELP_WEBHOOK: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::WEBHOOK_ENDPOINT, "webhook server endpoint e.g. http://localhost:8080/minio/events", false, "url", Sensitive),
        hkv(target::WEBHOOK_AUTH_TOKEN, "opaque string or JWT authorization token", true, "string", Secret),
        hkv(target::WEBHOOK_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::WEBHOOK_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
        hkv(target::WEBHOOK_CLIENT_CERT, "client cert for Webhook mTLS auth", true, "string", Sensitive),
        hkv(target::WEBHOOK_CLIENT_KEY, "client cert key for Webhook mTLS auth", true, "string", Sensitive),
    ])
});

pub static HELP_AMQP: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::AMQP_URL, "AMQP server endpoint e.g. `amqp://myuser:mypassword@localhost:5672`", false, "url", Sensitive),
        hkv(target::AMQP_EXCHANGE, "name of the AMQP exchange", true, "string", Plain),
        hkv(target::AMQP_EXCHANGE_TYPE, "AMQP exchange type", true, "string", Plain),
        hkv(target::AMQP_ROUTING_KEY, "routing key for publishing", true, "string", Sensitive),
        hkv(target::AMQP_MANDATORY, "quietly ignore undelivered messages when set to 'off', default is 'on'", true, "on|off", Plain),
        hkv(target::AMQP_IMMEDIATE, "return messages that cannot be delivered to a consumer straight away when set to 'on', default is 'off'", true, "on|off", Plain),
        hkv(target::AMQP_DURABLE, "persist queue across broker restarts when set to 'on', default is 'off'", true, "on|off", Plain),
        hkv(target::AMQP_NO_WAIT, "non-blocking message delivery when set to 'on', default is 'off'", true, "on|off", Plain),
        hkv(target::AMQP_INTERNAL, "set to 'on' for exchange to be not used directly by publishers, but only when bound to other exchanges", true, "on|off", Plain),
        hkv(target::AMQP_AUTO_DELETED, "auto delete queue when set to 'on', when there are no consumers", true, "on|off", Plain),
        hkv(target::AMQP_DELIVERY_MODE, "set to '1' for non-persistent or '2' for persistent queue", true, "number", Plain),
        hkv(target::AMQP_PUBLISHER_CONFIRMS, "enable consumer acknowledgement and publisher confirms, use this along with queue_dir for guaranteed delivery of all events", true, "on|off", Plain),
        hkv(target::AMQP_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::AMQP_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
    ])
});

pub static HELP_KAFKA: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::KAFKA_BROKERS, "comma separated list of Kafka broker addresses", false, "csv", Plain),
        hkv(target::KAFKA_TOPIC, "Kafka topic used for bucket notifications", true, "string", Plain),
        hkv(target::KAFKA_SASL_USERNAME, "username for SASL/PLAIN or SASL/SCRAM authentication", true, "string", Sensitive),
        hkv(target::KAFKA_SASL_PASSWORD, "password for SASL/PLAIN or SASL/SCRAM authentication", true, "string", Secret),
        hkv(target::KAFKA_SASL_MECHANISM, "sasl authentication mechanism, default 'plain'", true, "string", Plain),
        hkv(target::KAFKA_TLS_CLIENT_AUTH, "clientAuth determines the Kafka server's policy for TLS client auth", true, "string", Plain),
        hkv(target::KAFKA_SASL, "set to 'on' to enable SASL authentication", true, "on|off", Plain),
        hkv(target::KAFKA_TLS, "set to 'on' to enable TLS", true, "on|off", Plain),
        hkv(target::KAFKA_TLS_SKIP_VERIFY, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", Plain),
        hkv(target::KAFKA_CLIENT_TLS_CERT, "path to client certificate for mTLS auth", true, "path", Sensitive),
        hkv(target::KAFKA_CLIENT_TLS_KEY, "path to client key for mTLS auth", true, "path", Sensitive),
        hkv(target::KAFKA_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::KAFKA_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(target::KAFKA_VERSION, "specify the version of the Kafka cluster", true, "string", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
        hkv(target::KAFKA_COMPRESSION_CODEC, "specify compression_codec of the Kafka cluster", true, "none|snappy|gzip|lz4|zstd", Plain),
        hkv(target::KAFKA_COMPRESSION_LEVEL, "specify compression level of the Kafka cluster", true, "number", Plain),
        hkv(target::KAFKA_BATCH_SIZE, "batch size of the events; used only when queue_dir is set", true, "number", Plain),
        hkv(target::KAFKA_BATCH_COMMIT_TIMEOUT, "commit timeout set for the batch; used only when batch_size > 1", true, "duration", Plain),
    ])
});

pub static HELP_MQTT: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::MQTT_BROKER, "MQTT server endpoint e.g. `tcp://localhost:1883`", false, "uri", Sensitive),
        hkv(target::MQTT_TOPIC, "name of the MQTT topic to publish", false, "string", Plain),
        hkv(target::MQTT_USERNAME, "MQTT username", true, "string", Sensitive),
        hkv(target::MQTT_PASSWORD, "MQTT password", true, "string", Secret),
        hkv(target::MQTT_QO_S, "set the quality of service priority, defaults to '0'", true, "number", Plain),
        hkv(target::MQTT_KEEP_ALIVE_INTERVAL, "keep-alive interval for MQTT connections in s,m,h,d", true, "duration", Plain),
        hkv(target::MQTT_RECONNECT_INTERVAL, "reconnect interval for MQTT connections in s,m,h,d", true, "duration", Plain),
        hkv(target::MQTT_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::MQTT_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
    ])
});

pub static HELP_POSTGRES: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::POSTGRES_CONNECTION_STRING, r#"Postgres server connection-string e.g. "host=localhost port=5432 dbname=minio_events user=postgres password=password sslmode=disable""#, false, "string", Sensitive),
        hkv(target::POSTGRES_TABLE, "DB table name to store/update events, table is auto-created", false, "string", Plain),
        hkv(target::POSTGRES_FORMAT, FORMAT_COMMENT, false, "namespace*|access", Plain),
        hkv(target::POSTGRES_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::POSTGRES_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
        hkv(target::POSTGRES_MAX_OPEN_CONNECTIONS, "To set the maximum number of open connections to the database. The value is set to `2` by default.", true, "number", Plain),
    ])
});

pub static HELP_MY_SQL: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::MY_SQLDSN_STRING, r#"MySQL data-source-name connection string e.g. "<user>:<password>@tcp(<host>:<port>)/<database>""#, true, "string", Sensitive),
        hkv(target::MY_SQL_TABLE, "DB table name to store/update events, table is auto-created", false, "string", Plain),
        hkv(target::MY_SQL_FORMAT, FORMAT_COMMENT, false, "namespace*|access", Plain),
        hkv(target::MY_SQL_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::MY_SQL_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
        hkv(target::MY_SQL_MAX_OPEN_CONNECTIONS, "To set the maximum number of open connections to the database. The value is set to `2` by default.", true, "number", Plain),
    ])
});

pub static HELP_NATS: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::NATS_ADDRESS, "NATS server address e.g. '0.0.0.0:4222'", false, "address", Sensitive),
        hkv(target::NATS_SUBJECT, "NATS subscription subject", false, "string", Plain),
        hkv(target::NATS_USERNAME, "NATS username", true, "string", Sensitive),
        hkv(target::NATS_USER_CREDENTIALS, "path to NATS user credentials (.creds) file for JWT auth", true, "string", Sensitive),
        hkv(target::NATS_PASSWORD, "NATS password", true, "string", Secret),
        hkv(target::NATS_TOKEN, "NATS token", true, "string", Secret),
        hkv(target::NATSN_KEY_SEED, "path to NATS NKey seed file", true, "string", Sensitive),
        hkv(target::NATSTLS, "set to 'on' to enable TLS", true, "on|off", Plain),
        hkv(target::NATSTLS_SKIP_VERIFY, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", Plain),
        hkv(target::NATSTLS_HANDSHAKE_FIRST, "set to 'on' to perform TLS handshake before waiting for server INFO", true, "on|off", Plain),
        hkv(target::NATS_PING_INTERVAL, "client ping commands interval in s,m,h,d. Disabled by default", true, "duration", Plain),
        hkv(target::NATS_CERT_AUTHORITY, "path to certificate chain of the target NATS server", true, "string", Sensitive),
        hkv(target::NATS_CLIENT_CERT, "client cert for NATS mTLS auth", true, "string", Sensitive),
        hkv(target::NATS_CLIENT_KEY, "client cert key for NATS mTLS auth", true, "string", Sensitive),
        hkv(target::NATS_JET_STREAM, "enable JetStream support", true, "on|off", Plain),
        hkv(target::NATS_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::NATS_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(target::NATS_STREAMING, "[DEPRECATED] set to 'on', to use streaming NATS server", true, "on|off", Plain),
        hkv(target::NATS_STREAMING_ASYNC, "[DEPRECATED] set to 'on', to enable asynchronous publish", true, "on|off", Plain),
        hkv(target::NATS_STREAMING_MAX_PUB_ACKS_IN_FLIGHT, "[DEPRECATED] number of messages to publish without waiting for ACKs", true, "number", Plain),
        hkv(target::NATS_STREAMING_CLUSTER_ID, "[DEPRECATED] unique ID for NATS streaming cluster", true, "string", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
    ])
});

pub static HELP_NSQ: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::NSQ_ADDRESS, "NSQ server address e.g. '127.0.0.1:4150'", false, "address", Sensitive),
        hkv(target::NSQ_TOPIC, "NSQ topic", false, "string", Plain),
        hkv(target::NSQTLS, "set to 'on' to enable TLS", true, "on|off", Plain),
        hkv(target::NSQTLS_SKIP_VERIFY, r#"trust server TLS without verification, defaults to "on" (verify)"#, true, "on|off", Plain),
        hkv(target::NSQ_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::NSQ_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
    ])
});

pub static HELP_ES: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::ELASTIC_URL, "Elasticsearch server's address, with optional authentication info", false, "url", Sensitive),
        hkv(target::ELASTIC_INDEX, r#"Elasticsearch index to store/update events, index is auto-created"#, false, "string", Plain),
        hkv(target::ELASTIC_FORMAT, FORMAT_COMMENT, false, "namespace*|access", Plain),
        hkv(target::ELASTIC_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::ELASTIC_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(target::ELASTIC_USERNAME, "username for Elasticsearch basic-auth", true, "string", Sensitive),
        hkv(target::ELASTIC_PASSWORD, "password for Elasticsearch basic-auth", true, "string", Secret),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
    ])
});

pub static HELP_REDIS: LazyLock<HelpKVS> = LazyLock::new(|| {
    HelpKVS(vec![
        hkv(target::REDIS_ADDRESS, "Redis server's address. For example: `localhost:6379`", false, "address", Sensitive),
        hkv(target::REDIS_KEY, "Redis key to store/update events, key is auto-created", false, "string", Sensitive),
        hkv(target::REDIS_FORMAT, FORMAT_COMMENT, false, "namespace*|access", Plain),
        hkv(target::REDIS_PASSWORD, "Redis server password", true, "string", Secret),
        hkv(target::REDIS_USER, "Redis server user for the auth", true, "string", Plain),
        hkv(target::REDIS_QUEUE_DIR, QUEUE_DIR_COMMENT, true, "path", Plain),
        hkv(target::REDIS_QUEUE_LIMIT, QUEUE_LIMIT_COMMENT, true, "number", Plain),
        hkv(config::COMMENT, config::DEFAULT_COMMENT, true, "sentence", Plain),
    ])
});
