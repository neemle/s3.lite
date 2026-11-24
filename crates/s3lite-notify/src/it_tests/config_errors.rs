//! A notification target whose settings do not parse or do not validate is an error of the whole fetch, whichever kind it
//! is: one table, one bad setting per row on top of a good configuration of the kind.
use crate::it_tests::common::clean;
use s3lite_config::internal::config::{self, KVS};
use crate::internal::config::notify;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

/// `(sub-system, settings of a good target, the bad setting)`.
type Row = (&'static str, &'static [(&'static str, &'static str)], (&'static str, &'static str));

const AMQP: &[(&str, &str)] = &[("url", "amqp://user:pw@broker.test:5672/")];
const ES: &[(&str, &str)] = &[("url", "http://es.test:9200"), ("index", "events")];
const KAFKA: &[(&str, &str)] = &[("brokers", "kafka.test:9092"), ("topic", "t")];
const MQTT: &[(&str, &str)] = &[("broker", "tcp://mqtt.test:1883"), ("topic", "t")];
const MYSQL: &[(&str, &str)] = &[("dsn_string", "user:pw@tcp(db.test:3306)/events"), ("table", "events")];
const NATS: &[(&str, &str)] = &[("address", "nats.test:4222"), ("subject", "s")];
const NSQ: &[(&str, &str)] = &[("nsqd_address", "nsqd.test:4150"), ("topic", "t")];
const POSTGRES: &[(&str, &str)] = &[("connection_string", "host=db.test dbname=events"), ("table", "events")];
const REDIS: &[(&str, &str)] = &[("address", "redis.test:6379"), ("key", "events")];

const ROWS: &[Row] = &[
        (config::NOTIFY_AMQP_SUB_SYS, AMQP, ("url", "::bad")),
        (config::NOTIFY_AMQP_SUB_SYS, AMQP, ("delivery_mode", "fast")),
        (config::NOTIFY_AMQP_SUB_SYS, AMQP, ("queue_limit", "many")),
        (config::NOTIFY_AMQP_SUB_SYS, AMQP, ("queue_dir", "relative/dir")),
        (config::NOTIFY_ES_SUB_SYS, ES, ("url", "not a url")),
        (config::NOTIFY_ES_SUB_SYS, ES, ("queue_limit", "many")),
        (config::NOTIFY_ES_SUB_SYS, ES, ("index", "")),
        (config::NOTIFY_KAFKA_SUB_SYS, KAFKA, ("brokers", "")),
        (config::NOTIFY_KAFKA_SUB_SYS, KAFKA, ("brokers", "a b:c d")),
        (config::NOTIFY_KAFKA_SUB_SYS, KAFKA, ("queue_limit", "many")),
        (config::NOTIFY_KAFKA_SUB_SYS, KAFKA, ("tls_client_auth", "some")),
        (config::NOTIFY_KAFKA_SUB_SYS, KAFKA, ("batch_size", "many")),
        (config::NOTIFY_KAFKA_SUB_SYS, KAFKA, ("batch_commit_timeout", "soon")),
        (config::NOTIFY_KAFKA_SUB_SYS, KAFKA, ("version", "3.6")),
        (config::NOTIFY_MQTT_SUB_SYS, MQTT, ("broker", "::bad")),
        (config::NOTIFY_MQTT_SUB_SYS, MQTT, ("reconnect_interval", "soon")),
        (config::NOTIFY_MQTT_SUB_SYS, MQTT, ("keep_alive_interval", "soon")),
        (config::NOTIFY_MQTT_SUB_SYS, MQTT, ("queue_limit", "many")),
        (config::NOTIFY_MQTT_SUB_SYS, MQTT, ("qos", "high")),
        (config::NOTIFY_MQTT_SUB_SYS, MQTT, ("broker", "ftp://mqtt.test")),
        (config::NOTIFY_MY_SQL_SUB_SYS, MYSQL, ("queue_limit", "many")),
        (config::NOTIFY_MY_SQL_SUB_SYS, MYSQL, ("max_open_connections", "many")),
        (config::NOTIFY_MY_SQL_SUB_SYS, MYSQL, ("table", "")),
        (config::NOTIFY_NATS_SUB_SYS, NATS, ("address", "a b")),
        (config::NOTIFY_NATS_SUB_SYS, NATS, ("ping_interval", "often")),
        (config::NOTIFY_NATS_SUB_SYS, NATS, ("queue_limit", "many")),
        (config::NOTIFY_NATS_SUB_SYS, NATS, ("username", "events")),
        (config::NOTIFY_NSQ_SUB_SYS, NSQ, ("nsqd_address", "a b")),
        (config::NOTIFY_NSQ_SUB_SYS, NSQ, ("queue_limit", "many")),
        (config::NOTIFY_NSQ_SUB_SYS, NSQ, ("tls", "on")),
        (config::NOTIFY_POSTGRES_SUB_SYS, POSTGRES, ("queue_limit", "many")),
        (config::NOTIFY_POSTGRES_SUB_SYS, POSTGRES, ("max_open_connections", "many")),
        (config::NOTIFY_POSTGRES_SUB_SYS, POSTGRES, ("table", "")),
        (config::NOTIFY_REDIS_SUB_SYS, REDIS, ("address", "a b")),
        (config::NOTIFY_REDIS_SUB_SYS, REDIS, ("queue_limit", "many")),
        (config::NOTIFY_REDIS_SUB_SYS, REDIS, ("key", "")),
];

fn config_of(sub_sys: &str, good: &[(&str, &str)], bad: (&str, &str)) -> config::Config {
    let mut kvs: KVS = notify::DEFAULT_NOTIFICATION_KVS[sub_sys].clone();
    kvs.set("enable", "on");
    for (key, value) in good.iter().chain(std::iter::once(&bad)) {
        kvs.set(key, value);
    }
    let mut targets = HashMap::new();
    targets.insert("1".to_string(), kvs);
    let mut config = config::Config::default();
    config.insert(sub_sys.to_string(), targets);
    config
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_bad_setting_fails_the_fetch_of_its_sub_system() {
    let _e = clean();
    for (sub_sys, good, bad) in ROWS.iter().copied() {
        let config = config_of(sub_sys, good, bad);
        let result = notify::fetch_sub_sys_targets(&CancellationToken::new(), &config, sub_sys, None).await;
        assert!(result.is_err(), "{sub_sys} accepted {bad:?}");
    }
}
