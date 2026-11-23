use crate::prelude::Result;
use std::time::Duration;
use crate::internal::config;
use crate::internal::config::{KV, KVS};
use crate::internal::event::target;
use crate::internal::config::notify::legacy::notify_kvs::{check_legacy_database_target, enabled_kv, go_duration_string, insert_target, kv};

// SetNotifyNSQ - helper for config migration from older config.
pub fn set_notify_nsq(config: &mut config::Config, nsq_name: &str, cfg: target::NSQArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    cfg.ensure_valid()?;

    insert_target(config, config::NOTIFY_NSQ_SUB_SYS, nsq_name, nsq_kvs(&cfg));
    Ok(())
}

fn nsq_kvs(cfg: &target::NSQArgs) -> KVS {
    KVS(vec![
        enabled_kv(),
        kv(target::NSQ_ADDRESS, cfg.nsqd_address.string()),
        kv(target::NSQ_TOPIC, cfg.topic.clone()),
        kv(target::NSQTLS, config::format_bool(cfg.tls.enable)),
        kv(target::NSQTLS_SKIP_VERIFY, config::format_bool(cfg.tls.skip_verify)),
        kv(target::NSQ_QUEUE_DIR, cfg.queue_dir.clone()),
        kv(target::NSQ_QUEUE_LIMIT, (cfg.queue_limit as i64).to_string()),
    ])
}

// SetNotifyNATS - helper for config migration from older config.
pub fn set_notify_nats(config: &mut config::Config, nats_name: &str, cfg: target::NATSArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    cfg.ensure_valid()?;

    insert_target(config, config::NOTIFY_NATS_SUB_SYS, nats_name, nats_kvs(&cfg));
    Ok(())
}

fn nats_kvs(cfg: &target::NATSArgs) -> KVS {
    KVS(vec![
        enabled_kv(),
        kv(target::NATS_ADDRESS, cfg.address.string()),
        kv(target::NATS_SUBJECT, cfg.subject.clone()),
        kv(target::NATS_USERNAME, cfg.username.clone()),
        kv(target::NATS_USER_CREDENTIALS, cfg.user_credentials.clone()),
        kv(target::NATS_PASSWORD, cfg.password.clone()),
        kv(target::NATS_TOKEN, cfg.token.clone()),
        kv(target::NATSN_KEY_SEED, cfg.n_key_seed.clone()),
        kv(target::NATS_CERT_AUTHORITY, cfg.cert_authority.clone()),
        kv(target::NATS_CLIENT_CERT, cfg.client_cert.clone()),
        kv(target::NATS_CLIENT_KEY, cfg.client_key.clone()),
        kv(target::NATSTLS, config::format_bool(cfg.secure)),
        kv(target::NATSTLS_SKIP_VERIFY, config::format_bool(cfg.secure)),
        kv(target::NATSTLS_HANDSHAKE_FIRST, config::format_bool(cfg.tls_handshake_first)),
        kv(target::NATS_PING_INTERVAL, (cfg.ping_interval as i64).to_string()),
        kv(target::NATS_QUEUE_DIR, cfg.queue_dir.clone()),
        kv(target::NATS_QUEUE_LIMIT, (cfg.queue_limit as i64).to_string()),
    ])
}

// SetNotifyMySQL - helper for config migration from older config.
pub fn set_notify_my_sql(config: &mut config::Config, sql_name: &str, cfg: target::MySQLArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    let sub_sys = config::NOTIFY_MY_SQL_SUB_SYS;
    check_legacy_database_target(sub_sys, sql_name, target::MY_SQLDSN_STRING, &cfg.dsn, || cfg.ensure_valid())?;

    insert_target(config, sub_sys, sql_name, mysql_kvs(&cfg));
    Ok(())
}

fn mysql_kvs(config: &target::MySQLArgs) -> KVS {
    KVS(vec![
        enabled_kv(),
        kv(target::MY_SQL_FORMAT, config.format.clone()),
        kv(target::MY_SQLDSN_STRING, config.dsn.clone()),
        kv(target::MY_SQL_TABLE, config.table.clone()),
        kv(target::MY_SQL_QUEUE_DIR, config.queue_dir.clone()),
        kv(target::MY_SQL_QUEUE_LIMIT, (config.queue_limit as i64).to_string()),
        kv(target::MY_SQL_MAX_OPEN_CONNECTIONS, (config.max_open_connections as i64).to_string()),
    ])
}

// SetNotifyMQTT - helper for config migration from older config.
pub fn set_notify_mqtt(config: &mut config::Config, mqtt_name: &str, cfg: target::MQTTArgs) -> Result<()> {
    if !cfg.enable {
        return Ok(());
    }

    cfg.ensure_valid()?;

    config.get_mut(config::NOTIFY_MQTT_SUB_SYS).unwrap().insert(
        mqtt_name.to_string(),
        KVS(vec![
            kv(config::ENABLE, config::ENABLE_ON.to_string()),
            kv(target::MQTT_BROKER, cfg.broker.string()),
            kv(target::MQTT_TOPIC, cfg.topic.clone()),
            kv(target::MQTT_QO_S, format!("{}", cfg.qo_s)),
            kv(target::MQTT_USERNAME, cfg.user.clone()),
            kv(target::MQTT_PASSWORD, cfg.password.clone()),
            kv(target::MQTT_RECONNECT_INTERVAL, go_duration_string(cfg.max_reconnect_interval)),
            kv(target::MQTT_KEEP_ALIVE_INTERVAL, go_duration_string(cfg.keep_alive)),
            kv(target::MQTT_QUEUE_DIR, cfg.queue_dir.clone()),
            kv(target::MQTT_QUEUE_LIMIT, (cfg.queue_limit as i64).to_string()),
        ]),
    );

    Ok(())
}
