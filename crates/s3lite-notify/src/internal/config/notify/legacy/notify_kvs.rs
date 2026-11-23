use crate::prelude::Result;
use std::time::Duration;
use crate::internal::config;
use crate::internal::config::{KV, KVS};
use crate::internal::event::target;
use crate::internal::config::notify::legacy::legacy_database_target_error::LegacyDatabaseTargetError;

// Local shorthand for the Go composite literal `config.KV{Key: k, Value: v}`.
pub(super) fn kv(key: &str, value: String) -> KV {
    KV {
        key: key.to_string(),
        value,
        ..Default::default()
    }
}

// Go's time.Duration.String() formatting (used by MQTT interval values below).
pub(super) fn go_duration_string(duration: Duration) -> String {
    let nanos = duration.as_nanos();
    if nanos == 0 {
        return "0s".to_string();
    }
    if nanos < 1_000_000_000 {
        return go_sub_second_string(nanos);
    }
    let hours = nanos / 3_600_000_000_000;
    let rem = nanos % 3_600_000_000_000;
    let minutes = rem / 60_000_000_000;
    let seconds = rem % 60_000_000_000;
    let mut out = String::new();
    if hours > 0 {
        out += &format!("{hours}h");
    }
    if hours > 0 || minutes > 0 {
        out += &format!("{minutes}m");
    }
    out += &format!("{}s", fmt_frac(seconds, 9));
    out
}

// A duration below one second (given in nanoseconds) as ns, µs or ms.
fn go_sub_second_string(nanos: u128) -> String {
    if nanos < 1_000 {
        format!("{nanos}ns")
    } else if nanos < 1_000_000 {
        format!("{}µs", fmt_frac(nanos, 3))
    } else {
        format!("{}ms", fmt_frac(nanos, 6))
    }
}

fn fmt_frac(value: u128, prec: u32) -> String {
    let divisor = 10u128.pow(prec);
    let ip = value / divisor;
    let fp = value % divisor;
    if fp == 0 {
        return format!("{ip}");
    }
    let f = format!("{:0width$}", fp, width = prec as usize);
    format!("{}.{}", ip, f.trim_end_matches('0'))
}

// Stores the migrated key/value set of one target under its sub-system.
pub(super) fn insert_target(config: &mut config::Config, sub_sys: &str, name: &str, kvs: KVS) {
    config.get_mut(sub_sys).unwrap().insert(name.to_string(), kvs);
}

pub(super) fn enabled_kv() -> KV {
    kv(config::ENABLE, config::ENABLE_ON.to_string())
}

// SetNotifyKafka - helper for config migration from older config.
pub fn set_notify_kafka(config: &mut config::Config, name: &str, cfg: target::KafkaArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    cfg.ensure_valid()?;

    insert_target(config, config::NOTIFY_KAFKA_SUB_SYS, name, kafka_kvs(&cfg));
    Ok(())
}

fn kafka_kvs(cfg: &target::KafkaArgs) -> KVS {
    let brokers: Vec<String> = cfg.brokers.iter().map(|broker| broker.string()).collect();
    KVS(vec![
        enabled_kv(),
        kv(target::KAFKA_BROKERS, brokers.join(config::VALUE_SEPARATOR)),
        kv(target::KAFKA_TOPIC, cfg.topic.clone()),
        kv(target::KAFKA_QUEUE_DIR, cfg.queue_dir.clone()),
        kv(target::KAFKA_CLIENT_TLS_CERT, cfg.tls.client_tls_cert.clone()),
        kv(target::KAFKA_CLIENT_TLS_KEY, cfg.tls.client_tls_key.clone()),
        kv(target::KAFKA_QUEUE_LIMIT, (cfg.queue_limit as i64).to_string()),
        kv(target::KAFKA_TLS, config::format_bool(cfg.tls.enable)),
        kv(target::KAFKA_TLS_SKIP_VERIFY, config::format_bool(cfg.tls.skip_verify)),
        kv(target::KAFKA_TLS_CLIENT_AUTH, (cfg.tls.client_auth as i64).to_string()),
        kv(target::KAFKA_SASL, config::format_bool(cfg.sasl.enable)),
        kv(target::KAFKA_SASL_USERNAME, cfg.sasl.user.clone()),
        kv(target::KAFKA_SASL_PASSWORD, cfg.sasl.password.clone()),
        kv(target::KAFKA_COMPRESSION_CODEC, cfg.producer.compression.clone()),
        kv(target::KAFKA_COMPRESSION_LEVEL, (cfg.producer.compression_level as i64).to_string()),
    ])
}

// SetNotifyAMQP - helper for config migration from older config.
pub fn set_notify_amqp(config: &mut config::Config, amqp_name: &str, cfg: target::AMQPArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    cfg.ensure_valid()?;

    insert_target(config, config::NOTIFY_AMQP_SUB_SYS, amqp_name, amqp_kvs(&cfg));
    Ok(())
}

fn amqp_kvs(cfg: &target::AMQPArgs) -> KVS {
    KVS(vec![
        enabled_kv(),
        kv(target::AMQP_URL, cfg.url.clone()),
        kv(target::AMQP_EXCHANGE, cfg.exchange.clone()),
        kv(target::AMQP_ROUTING_KEY, cfg.routing_key.clone()),
        kv(target::AMQP_EXCHANGE_TYPE, cfg.exchange_type.clone()),
        kv(target::AMQP_DELIVERY_MODE, (cfg.delivery_mode as i64).to_string()),
        kv(target::AMQP_MANDATORY, config::format_bool(cfg.mandatory)),
        kv(target::AMQP_IMMEDIATE, config::format_bool(cfg.immediate)),
        kv(target::AMQP_INTERNAL, config::format_bool(cfg.internal)),
        kv(target::AMQP_DURABLE, config::format_bool(cfg.durable)),
        kv(target::AMQP_NO_WAIT, config::format_bool(cfg.no_wait)),
        kv(target::AMQP_AUTO_DELETED, config::format_bool(cfg.auto_deleted)),
        kv(target::AMQP_QUEUE_DIR, cfg.queue_dir.clone()),
        kv(target::AMQP_QUEUE_LIMIT, (cfg.queue_limit as i64).to_string()),
    ])
}

// SetNotifyES - helper for config migration from older config.
pub fn set_notify_es(config: &mut config::Config, es_name: &str, cfg: target::ElasticsearchArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    cfg.ensure_valid()?;

    insert_target(config, config::NOTIFY_ES_SUB_SYS, es_name, es_kvs(&cfg));
    Ok(())
}

fn es_kvs(config: &target::ElasticsearchArgs) -> KVS {
    KVS(vec![
        enabled_kv(),
        kv(target::ELASTIC_FORMAT, config.format.clone()),
        kv(target::ELASTIC_URL, config.url.string()),
        kv(target::ELASTIC_INDEX, config.index.clone()),
        kv(target::ELASTIC_QUEUE_DIR, config.queue_dir.clone()),
        kv(target::ELASTIC_QUEUE_LIMIT, (config.queue_limit as i64).to_string()),
        kv(target::ELASTIC_USERNAME, config.username.clone()),
        kv(target::ELASTIC_PASSWORD, config.password.clone()),
    ])
}

// SetNotifyRedis - helper for config migration from older config.
pub fn set_notify_redis(config: &mut config::Config, redis_name: &str, cfg: target::RedisArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    cfg.ensure_valid()?;

    insert_target(config, config::NOTIFY_REDIS_SUB_SYS, redis_name, redis_kvs(&cfg));
    Ok(())
}

fn redis_kvs(config: &target::RedisArgs) -> KVS {
    KVS(vec![
        enabled_kv(),
        kv(target::REDIS_FORMAT, config.format.clone()),
        kv(target::REDIS_ADDRESS, config.addr.string()),
        kv(target::REDIS_PASSWORD, config.password.clone()),
        kv(target::REDIS_USER, config.user.clone()),
        kv(target::REDIS_KEY, config.key.clone()),
        kv(target::REDIS_QUEUE_DIR, config.queue_dir.clone()),
        kv(target::REDIS_QUEUE_LIMIT, (config.queue_limit as i64).to_string()),
    ])
}

// SetNotifyWebhook - helper for config migration from older config.
pub fn set_notify_webhook(config: &mut config::Config, wh_name: &str, cfg: target::WebhookArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    cfg.ensure_valid()?;

    insert_target(config, config::NOTIFY_WEBHOOK_SUB_SYS, wh_name, webhook_kvs(&cfg));
    Ok(())
}

fn webhook_kvs(config: &target::WebhookArgs) -> KVS {
    KVS(vec![
        enabled_kv(),
        kv(target::WEBHOOK_ENDPOINT, config.endpoint.string()),
        kv(target::WEBHOOK_AUTH_TOKEN, config.auth_token.clone()),
        kv(target::WEBHOOK_QUEUE_DIR, config.queue_dir.clone()),
        kv(target::WEBHOOK_QUEUE_LIMIT, (config.queue_limit as i64).to_string()),
        kv(target::WEBHOOK_CLIENT_CERT, config.client_cert.clone()),
        kv(target::WEBHOOK_CLIENT_KEY, config.client_key.clone()),
    ])
}

// A database target without a connection string, or with settings that do not validate, is not migrated.
pub(super) fn check_legacy_database_target(
    subsystem: &str,
    name: &str,
    connection_key: &str,
    connection: &str,
    validate: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let failure = |invalid: bool| LegacyDatabaseTargetError {
        subsystem: subsystem.to_string(),
        target: name.to_string(),
        connection_key: connection_key.to_string(),
        invalid,
    };
    if connection.is_empty() {
        return Err(failure(false).into());
    }
    if validate().is_err() {
        return Err(failure(true).into());
    }
    Ok(())
}

// SetNotifyPostgres - helper for config migration from older config.
pub fn set_notify_postgres(config: &mut config::Config, psq_name: &str, cfg: target::PostgreSQLArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    let sub_sys = config::NOTIFY_POSTGRES_SUB_SYS;
    check_legacy_database_target(sub_sys, psq_name, target::POSTGRES_CONNECTION_STRING, &cfg.connection_string, || cfg.ensure_valid())?;

    insert_target(config, sub_sys, psq_name, postgres_kvs(&cfg));
    Ok(())
}

fn postgres_kvs(config: &target::PostgreSQLArgs) -> KVS {
    KVS(vec![
        enabled_kv(),
        kv(target::POSTGRES_FORMAT, config.format.clone()),
        kv(target::POSTGRES_CONNECTION_STRING, config.connection_string.clone()),
        kv(target::POSTGRES_TABLE, config.table.clone()),
        kv(target::POSTGRES_QUEUE_DIR, config.queue_dir.clone()),
        kv(target::POSTGRES_QUEUE_LIMIT, (config.queue_limit as i64).to_string()),
        kv(target::POSTGRES_MAX_OPEN_CONNECTIONS, (config.max_open_connections as i64).to_string()),
    ])
}
