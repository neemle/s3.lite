use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::config::KVS;
use crate::internal::event::target;
use crate::internal::config::notify::parse::targets_kafka::collect_targets;
use crate::internal::config::notify::parse::amqp_args::amqp_args_from;
use crate::internal::config::notify::parse::constants::{DEFAULT_AMQPKVS, DEFAULT_ESKVS, DEFAULT_MY_SQLKVS, DEFAULT_NATSKVS, DEFAULT_NSQKVS, DEFAULT_POSTGRES_KVS, DEFAULT_REDIS_KVS, DEFAULT_WEBHOOK_KVS, LEGACY_NATS_USER_CREDENTIALS_KEY};
use crate::internal::config::notify::parse::target_env::TargetEnv;

#[cfg(test)]
#[path = "args_notify_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "queue_limit_tests.rs"]
mod queue_limit_tests;

pub(super) fn mqtt_args_from(target_env: &TargetEnv, root_c_as: Option<Vec<u8>>) -> Result<target::MQTTArgs> {
    let broker_url = xnet::parse_url(&target_env.get(target::ENV_MQTT_BROKER, target::MQTT_BROKER))?;
    let reconnect_interval = s3lite_time::parse_signed_duration(&target_env.get(target::ENV_MQTT_RECONNECT_INTERVAL, target::MQTT_RECONNECT_INTERVAL))?;
    let keep_alive_interval = s3lite_time::parse_signed_duration(&target_env.get(target::ENV_MQTT_KEEP_ALIVE_INTERVAL, target::MQTT_KEEP_ALIVE_INTERVAL))?;
    let queue_limit: u64 = target_env.parse(target::ENV_MQTT_QUEUE_LIMIT, target::MQTT_QUEUE_LIMIT)?;
    // Parse uint8 value
    let qos: u8 = target_env.parse(target::ENV_MQTT_QO_S, target::MQTT_QO_S)?;

    let mqtt_args = target::MQTTArgs {
        enable: true,
        broker: broker_url,
        topic: target_env.get(target::ENV_MQTT_TOPIC, target::MQTT_TOPIC),
        qo_s: qos,
        user: target_env.get(target::ENV_MQTT_USERNAME, target::MQTT_USERNAME),
        password: target_env.get(target::ENV_MQTT_PASSWORD, target::MQTT_PASSWORD),
        max_reconnect_interval: reconnect_interval.to_std(),
        keep_alive: keep_alive_interval.to_std(),
        root_c_as: root_c_as,
        queue_dir: target_env.get(target::ENV_MQTT_QUEUE_DIR, target::MQTT_QUEUE_DIR),
        queue_limit: queue_limit,
        ..Default::default()
    };
    mqtt_args.ensure_valid()?;
    Ok(mqtt_args)
}

// GetNotifyMySQL - returns a map of registered notification 'mysql' targets
pub(crate) fn get_notify_my_sql(mysql_kvs: &HashMap<String, KVS>) -> Result<HashMap<String, target::MySQLArgs>> {
    collect_targets(mysql_kvs, target::ENV_MY_SQL_ENABLE, &DEFAULT_MY_SQLKVS, mysql_args_from)
}

fn mysql_args_from(target_env: &TargetEnv) -> Result<target::MySQLArgs> {
    let queue_limit: u64 = target_env.parse(target::ENV_MY_SQL_QUEUE_LIMIT, target::MY_SQL_QUEUE_LIMIT)?;
    let max_open_connections: i64 = target_env.parse(target::ENV_MY_SQL_MAX_OPEN_CONNECTIONS, target::MY_SQL_MAX_OPEN_CONNECTIONS)?;
    let mysql_args = target::MySQLArgs {
        enable: true,
        format: target_env.get(target::ENV_MY_SQL_FORMAT, target::MY_SQL_FORMAT),
        dsn: target_env.get(target::ENV_MY_SQLDSN_STRING, target::MY_SQLDSN_STRING),
        table: target_env.get(target::ENV_MY_SQL_TABLE, target::MY_SQL_TABLE),
        queue_dir: target_env.get(target::ENV_MY_SQL_QUEUE_DIR, target::MY_SQL_QUEUE_DIR),
        queue_limit: queue_limit,
        max_open_connections: max_open_connections as _,
        ..Default::default()
    };
    mysql_args.ensure_valid()?;
    Ok(mysql_args)
}

// GetNotifyNATS - returns a map of registered notification 'nats' targets
pub(crate) fn get_notify_nats(nats_kvs: &HashMap<String, KVS>, root_c_as: Option<Vec<u8>>) -> Result<HashMap<String, target::NATSArgs>> {
    collect_targets(nats_kvs, target::ENV_NATS_ENABLE, &DEFAULT_NATSKVS, |target_env| nats_args_from(target_env, root_c_as.clone()))
}

fn nats_args_from(target_env: &TargetEnv, root_c_as: Option<Vec<u8>>) -> Result<target::NATSArgs> {
    let address = xnet::parse_host(&target_env.get(target::ENV_NATS_ADDRESS, target::NATS_ADDRESS))?;
    let ping_setting = target_env.get(target::ENV_NATS_PING_INTERVAL, target::NATS_PING_INTERVAL);
    let ping_interval = parse_nats_ping_interval(&ping_setting)?;
    let queue_limit: u64 = target_env.parse(target::ENV_NATS_QUEUE_LIMIT, target::NATS_QUEUE_LIMIT)?;

    let mut nats_args = target::NATSArgs {
        enable: true,
        address: address,
        subject: target_env.get(target::ENV_NATS_SUBJECT, target::NATS_SUBJECT),
        username: target_env.get(target::ENV_NATS_USERNAME, target::NATS_USERNAME),
        user_credentials: target_env.or_env(target::ENV_NATS_USER_CREDENTIALS, &nats_user_credentials(target_env)),
        password: target_env.get(target::ENV_NATS_PASSWORD, target::NATS_PASSWORD),
        cert_authority: target_env.get(target::ENV_NATS_CERT_AUTHORITY, target::NATS_CERT_AUTHORITY),
        client_cert: target_env.get(target::ENV_NATS_CLIENT_CERT, target::NATS_CLIENT_CERT),
        client_key: target_env.get(target::ENV_NATS_CLIENT_KEY, target::NATS_CLIENT_KEY),
        token: target_env.get(target::ENV_NATS_TOKEN, target::NATS_TOKEN),
        n_key_seed: target_env.get(target::ENV_NATSN_KEY_SEED, target::NATSN_KEY_SEED),
        tls: target_env.is_on(target::ENV_NATSTLS, target::NATSTLS),
        tls_skip_verify: target_env.is_on(target::ENV_NATSTLS_SKIP_VERIFY, target::NATSTLS_SKIP_VERIFY),
        tls_handshake_first: target_env.is_on(target::ENV_NATS_TLS_HANDSHAKE_FIRST, target::NATSTLS_HANDSHAKE_FIRST),
        ping_interval: ping_interval,
        queue_dir: target_env.get(target::ENV_NATS_QUEUE_DIR, target::NATS_QUEUE_DIR),
        queue_limit: queue_limit,
        root_c_as: root_c_as,
        ..Default::default()
    };
    nats_args.jet_stream.enable = target_env.is_on(target::ENV_NATS_JET_STREAM, target::NATS_JET_STREAM);
    nats_args.ensure_valid()?;
    Ok(nats_args)
}

fn parse_nats_ping_interval(setting: &str) -> Result<i64> {
    use s3lite_kernel::domain::kernel::xtime;

    match setting.parse() {
        Ok(nanos) => Ok(nanos), // Legacy configuration wrote Go durations as nanoseconds.
        Err(_) => xtime::parse_duration(setting).map(|duration| duration.std_duration().as_nanos() as i64),
    }
}

// The user credentials from the config; falls back to the legacy key written by pre-fix migration
// code, tolerated for compatibility. The proper user_credentials key wins when both are present,
// and the environment still overrides both.
fn nats_user_credentials(target_env: &TargetEnv) -> String {
    let user_credentials = target_env.raw(target::NATS_USER_CREDENTIALS);
    if user_credentials.is_empty() { target_env.raw(LEGACY_NATS_USER_CREDENTIALS_KEY) } else { user_credentials }
}

// GetNotifyNSQ - returns a map of registered notification 'nsq' targets
pub(crate) fn get_notify_nsq(nsq_kvs: &HashMap<String, KVS>) -> Result<HashMap<String, target::NSQArgs>> {
    collect_targets(nsq_kvs, target::ENV_NSQ_ENABLE, &DEFAULT_NSQKVS, nsq_args_from)
}

fn nsq_args_from(target_env: &TargetEnv) -> Result<target::NSQArgs> {
    let nsqd_address = xnet::parse_host(&target_env.get(target::ENV_NSQ_ADDRESS, target::NSQ_ADDRESS))?;
    let queue_limit: u64 = target_env.parse(target::ENV_NSQ_QUEUE_LIMIT, target::NSQ_QUEUE_LIMIT)?;

    let mut nsq_args = target::NSQArgs {
        enable: true,
        nsqd_address: nsqd_address,
        topic: target_env.get(target::ENV_NSQ_TOPIC, target::NSQ_TOPIC),
        queue_dir: target_env.get(target::ENV_NSQ_QUEUE_DIR, target::NSQ_QUEUE_DIR),
        queue_limit: queue_limit,
        ..Default::default()
    };
    nsq_args.tls.enable = target_env.is_on(target::ENV_NSQTLS, target::NSQTLS);
    nsq_args.tls.skip_verify = target_env.is_on(target::ENV_NSQTLS_SKIP_VERIFY, target::NSQTLS_SKIP_VERIFY);
    nsq_args.ensure_valid()?;
    Ok(nsq_args)
}

// GetNotifyPostgres - returns a map of registered notification 'postgres' targets
pub(crate) fn get_notify_postgres(postgres_kvs: &HashMap<String, KVS>) -> Result<HashMap<String, target::PostgreSQLArgs>> {
    collect_targets(postgres_kvs, target::ENV_POSTGRES_ENABLE, &DEFAULT_POSTGRES_KVS, psql_args_from)
}

fn parse_queue_limit(target_env: &TargetEnv<'_>, env_name: &str, key: &str) -> Result<u64> {
    let limit: i64 = target_env.parse(env_name, key)?;
    u64::try_from(limit).map_err(|_| anyhow!("queue limit cannot be negative"))
}

fn psql_args_from(target_env: &TargetEnv) -> Result<target::PostgreSQLArgs> {
    let queue_limit = parse_queue_limit(target_env, target::ENV_POSTGRES_QUEUE_LIMIT, target::POSTGRES_QUEUE_LIMIT)?;
    let max_open_connections: i64 = target_env.parse(target::ENV_POSTGRES_MAX_OPEN_CONNECTIONS, target::POSTGRES_MAX_OPEN_CONNECTIONS)?;
    let psql_args = target::PostgreSQLArgs {
        enable: true,
        format: target_env.get(target::ENV_POSTGRES_FORMAT, target::POSTGRES_FORMAT),
        connection_string: target_env.get(target::ENV_POSTGRES_CONNECTION_STRING, target::POSTGRES_CONNECTION_STRING),
        table: target_env.get(target::ENV_POSTGRES_TABLE, target::POSTGRES_TABLE),
        queue_dir: target_env.get(target::ENV_POSTGRES_QUEUE_DIR, target::POSTGRES_QUEUE_DIR),
        queue_limit,
        max_open_connections: max_open_connections as _,
        ..Default::default()
    };
    psql_args.ensure_valid()?;
    Ok(psql_args)
}

// GetNotifyRedis - returns a map of registered notification 'redis' targets
pub(crate) fn get_notify_redis(redis_kvs: &HashMap<String, KVS>) -> Result<HashMap<String, target::RedisArgs>> {
    collect_targets(redis_kvs, target::ENV_REDIS_ENABLE, &DEFAULT_REDIS_KVS, redis_args_from)
}

fn redis_args_from(target_env: &TargetEnv) -> Result<target::RedisArgs> {
    let address = xnet::parse_host(&target_env.get(target::ENV_REDIS_ADDRESS, target::REDIS_ADDRESS))?;
    let queue_limit = parse_queue_limit(target_env, target::ENV_REDIS_QUEUE_LIMIT, target::REDIS_QUEUE_LIMIT)?;
    let redis_args = target::RedisArgs {
        enable: true,
        format: target_env.get(target::ENV_REDIS_FORMAT, target::REDIS_FORMAT),
        addr: address,
        password: target_env.get(target::ENV_REDIS_PASSWORD, target::REDIS_PASSWORD),
        user: target_env.get(target::ENV_REDIS_USER, target::REDIS_USER),
        key: target_env.get(target::ENV_REDIS_KEY, target::REDIS_KEY),
        queue_dir: target_env.get(target::ENV_REDIS_QUEUE_DIR, target::REDIS_QUEUE_DIR),
        queue_limit,
        ..Default::default()
    };
    redis_args.ensure_valid()?;
    Ok(redis_args)
}

// GetNotifyWebhook - returns a map of registered notification 'webhook' targets
pub fn get_notify_webhook(
    webhook_kvs: &HashMap<String, KVS>,
    transport: Option<reqwest::Client>,
) -> Result<HashMap<String, target::WebhookArgs>> {
    collect_targets(webhook_kvs, target::ENV_WEBHOOK_ENABLE, &DEFAULT_WEBHOOK_KVS, |target_env| webhook_args_from(target_env, &transport))
}

fn webhook_args_from(target_env: &TargetEnv, transport: &Option<reqwest::Client>) -> Result<target::WebhookArgs> {
    let url = xnet::parse_httpurl(&target_env.get(target::ENV_WEBHOOK_ENDPOINT, target::WEBHOOK_ENDPOINT))?;
    let queue_limit = parse_queue_limit(target_env, target::ENV_WEBHOOK_QUEUE_LIMIT, target::WEBHOOK_QUEUE_LIMIT)?;
    let webhook_args = target::WebhookArgs {
        enable: true,
        endpoint: url,
        transport: transport.clone().map(Arc::new),
        auth_token: target_env.get(target::ENV_WEBHOOK_AUTH_TOKEN, target::WEBHOOK_AUTH_TOKEN),
        queue_dir: target_env.get(target::ENV_WEBHOOK_QUEUE_DIR, target::WEBHOOK_QUEUE_DIR),
        queue_limit,
        client_cert: target_env.get(target::ENV_WEBHOOK_CLIENT_CERT, target::WEBHOOK_CLIENT_CERT),
        client_key: target_env.get(target::ENV_WEBHOOK_CLIENT_KEY, target::WEBHOOK_CLIENT_KEY),
        ..Default::default()
    };
    webhook_args.ensure_valid()?;
    Ok(webhook_args)
}

// GetNotifyES - returns a map of registered notification 'elasticsearch' targets
pub(crate) fn get_notify_es(es_kvs: &HashMap<String, KVS>, transport: Option<reqwest::Client>) -> Result<HashMap<String, target::ElasticsearchArgs>> {
    collect_targets(es_kvs, target::ENV_ELASTIC_ENABLE, &DEFAULT_ESKVS, |target_env| es_args_from(target_env, &transport))
}

fn es_args_from(target_env: &TargetEnv, transport: &Option<reqwest::Client>) -> Result<target::ElasticsearchArgs> {
    let url = xnet::parse_httpurl(&target_env.get(target::ENV_ELASTIC_URL, target::ELASTIC_URL))?;
    let queue_limit = parse_queue_limit(target_env, target::ENV_ELASTIC_QUEUE_LIMIT, target::ELASTIC_QUEUE_LIMIT)?;
    let es_args = target::ElasticsearchArgs {
        enable: true,
        format: target_env.get(target::ENV_ELASTIC_FORMAT, target::ELASTIC_FORMAT),
        url: url,
        index: target_env.get(target::ENV_ELASTIC_INDEX, target::ELASTIC_INDEX),
        queue_dir: target_env.get(target::ENV_ELASTIC_QUEUE_DIR, target::ELASTIC_QUEUE_DIR),
        queue_limit,
        transport: transport.clone().map(Arc::new),
        username: target_env.get(target::ENV_ELASTIC_USERNAME, target::ELASTIC_USERNAME),
        password: target_env.get(target::ENV_ELASTIC_PASSWORD, target::ELASTIC_PASSWORD),
        ..Default::default()
    };
    es_args.ensure_valid()?;
    Ok(es_args)
}

// amqp091.ParseURI stand-in.
// TODO(port): github.com/rabbitmq/amqp091-go ParseURI -- no Rust AMQP crate mapped yet
pub(super) fn amqp091_parse_uri(uri: &str) -> Result<target::AmqpURI> {
    let url = url::Url::parse(uri).map_err(anyhow::Error::new)?;
    let default_port = match url.scheme() {
        "amqp" => 5672,
        "amqps" => 5671,
        _ => return Err(anyhow!("AMQP scheme must be either 'amqp://' or 'amqps://'")),
    };
    // host / port / vhost are validated and defaulted like amqp091.ParseURI (localhost, 5672 / 5671, "/").
    let host = url.host_str().unwrap_or("localhost");
    let port = url.port().unwrap_or(default_port);
    let mut out = format!("{}://", url.scheme());
    if !url.username().is_empty() || url.password().is_some() {
        out.push_str(url.username());
        if let Some(password) = url.password() {
            out.push(':');
            out.push_str(password);
        }
        out.push('@');
    }
    out.push_str(&format!("{host}:{port}"));
    out.push_str(if url.path().is_empty() { "/" } else { url.path() });
    if let Some(query) = url.query() {
        out.push('?');
        out.push_str(query);
    }
    Ok(out)
}

// GetNotifyAMQP - returns a map of registered notification 'amqp' targets
pub fn get_notify_amqp(amqp_kvs: &HashMap<String, KVS>) -> Result<HashMap<String, target::AMQPArgs>> {
    collect_targets(amqp_kvs, target::ENV_AMQP_ENABLE, &DEFAULT_AMQPKVS, amqp_args_from)
}
