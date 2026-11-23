//! The migration of the old per-kind configuration (typed arguments in config.json) to key/value sets, and the help
//! tables of the sub-systems.
use s3lite_config::internal::config::{self, KVS};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_notify::internal::config::notify;
use s3lite_notify::internal::event::target::{
    AMQPArgs, ElasticsearchArgs, KafkaArgs, MQTTArgs, MySQLArgs, NATSArgs, NSQArgs, PostgreSQLArgs,
    RedisArgs, WebhookArgs, mqtt, nats,
};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use std::collections::HashMap;
use std::time::Duration;

fn empty_config() -> config::Config {
    let mut all = config::Config::default();
    for sub_sys in [
        config::NOTIFY_AMQP_SUB_SYS,
        config::NOTIFY_ES_SUB_SYS,
        config::NOTIFY_KAFKA_SUB_SYS,
        config::NOTIFY_MQTT_SUB_SYS,
        config::NOTIFY_MY_SQL_SUB_SYS,
        config::NOTIFY_NATS_SUB_SYS,
        config::NOTIFY_NSQ_SUB_SYS,
        config::NOTIFY_POSTGRES_SUB_SYS,
        config::NOTIFY_REDIS_SUB_SYS,
        config::NOTIFY_WEBHOOK_SUB_SYS,
    ] {
        all.insert(sub_sys.to_string(), HashMap::new());
    }
    all
}

fn host(text: &str) -> xnet::Host {
    xnet::parse_host(text).unwrap()
}

fn value<'a>(all: &'a config::Config, sub_sys: &str, key: &str) -> Option<&'a str> {
    let kvs: &KVS = all.get(sub_sys)?.get("1")?;
    kvs.0.iter().find(|kv| kv.key == key).map(|kv| kv.value.as_str())
}

#[test]
fn every_enabled_kind_is_migrated_with_its_settings() {
    let mut all = empty_config();
    notify::set_notify_kafka(&mut all, "1", KafkaArgs { enable: true, brokers: vec![host("k1:9092"), host("k2:9092")], topic: "t".into(), ..Default::default() }).unwrap();
    notify::set_notify_amqp(&mut all, "1", AMQPArgs { enable: true, url: "amqp://broker.test:5672/".into(), exchange: "ex".into(), delivery_mode: 2, ..Default::default() }).unwrap();
    let es = ElasticsearchArgs { enable: true, format: "namespace".into(), url: xnet::parse_url("http://es.test:9200").unwrap(), index: "events".into(), ..Default::default() };
    notify::set_notify_es(&mut all, "1", es).unwrap();
    notify::set_notify_redis(&mut all, "1", RedisArgs { enable: true, format: "access".into(), addr: host("redis.test:6379"), key: "k".into(), ..Default::default() }).unwrap();
    let hook = WebhookArgs { enable: true, endpoint: xnet::parse_httpurl("http://hooks.test/x").unwrap(), auth_token: "t".into(), ..Default::default() };
    notify::set_notify_webhook(&mut all, "1", hook).unwrap();
    notify::set_notify_nsq(&mut all, "1", NSQArgs { enable: true, nsqd_address: host("nsqd.test:4150"), topic: "t".into(), ..Default::default() }).unwrap();
    let nats = NATSArgs { enable: true, address: host("nats.test:4222"), subject: "s".into(), ..Default::default() };
    notify::set_notify_nats(&mut all, "1", nats).unwrap();
    let mqtt = MQTTArgs { enable: true, broker: xnet::parse_url("tcp://mqtt.test:1883").unwrap(), topic: "t".into(), ..Default::default() };
    notify::set_notify_mqtt(&mut all, "1", mqtt).unwrap();
    notify::set_notify_my_sql(&mut all, "1", MySQLArgs { enable: true, dsn: "u:p@tcp(db.test:3306)/events".into(), table: "events".into(), ..Default::default() }).unwrap();
    notify::set_notify_postgres(&mut all, "1", PostgreSQLArgs { enable: true, connection_string: "host=db.test dbname=events".into(), table: "events".into(), ..Default::default() }).unwrap();
    assert_eq!(value(&all, config::NOTIFY_KAFKA_SUB_SYS, "brokers"), Some("k1:9092,k2:9092"));
    assert_eq!(value(&all, config::NOTIFY_AMQP_SUB_SYS, "exchange"), Some("ex"));
    assert_eq!(value(&all, config::NOTIFY_ES_SUB_SYS, "index"), Some("events"));
    assert_eq!(value(&all, config::NOTIFY_REDIS_SUB_SYS, "format"), Some("access"));
    assert_eq!(value(&all, config::NOTIFY_WEBHOOK_SUB_SYS, "auth_token"), Some("t"));
    assert_eq!(value(&all, config::NOTIFY_NSQ_SUB_SYS, "topic"), Some("t"));
    assert_eq!(value(&all, config::NOTIFY_NATS_SUB_SYS, "subject"), Some("s"));
    assert_eq!(value(&all, config::NOTIFY_MQTT_SUB_SYS, "topic"), Some("t"));
    assert_eq!(value(&all, config::NOTIFY_MY_SQL_SUB_SYS, "table"), Some("events"));
    assert_eq!(value(&all, config::NOTIFY_POSTGRES_SUB_SYS, "table"), Some("events"));
    for sub_sys in all.keys() {
        assert_eq!(value(&all, sub_sys, "enable"), Some("on"), "{sub_sys}");
    }
}

#[test]
fn a_disabled_target_is_not_migrated() {
    let mut all = empty_config();
    notify::set_notify_kafka(&mut all, "1", KafkaArgs::default()).unwrap();
    notify::set_notify_amqp(&mut all, "1", AMQPArgs::default()).unwrap();
    notify::set_notify_es(&mut all, "1", ElasticsearchArgs::default()).unwrap();
    notify::set_notify_redis(&mut all, "1", RedisArgs::default()).unwrap();
    notify::set_notify_webhook(&mut all, "1", WebhookArgs::default()).unwrap();
    notify::set_notify_nsq(&mut all, "1", NSQArgs::default()).unwrap();
    notify::set_notify_nats(&mut all, "1", NATSArgs::default()).unwrap();
    notify::set_notify_mqtt(&mut all, "1", MQTTArgs::default()).unwrap();
    notify::set_notify_my_sql(&mut all, "1", MySQLArgs::default()).unwrap();
    notify::set_notify_postgres(&mut all, "1", PostgreSQLArgs::default()).unwrap();
    assert!(all.values().all(HashMap::is_empty));
}

#[test]
fn an_invalid_enabled_target_is_not_migrated() {
    let mut all = empty_config();
    assert!(notify::set_notify_kafka(&mut all, "1", KafkaArgs { enable: true, ..Default::default() }).is_err());
    assert!(notify::set_notify_amqp(&mut all, "1", AMQPArgs { enable: true, url: "not a url".into(), ..Default::default() }).is_err());
    assert!(notify::set_notify_es(&mut all, "1", ElasticsearchArgs { enable: true, ..Default::default() }).is_err());
    assert!(notify::set_notify_redis(&mut all, "1", RedisArgs { enable: true, ..Default::default() }).is_err());
    assert!(notify::set_notify_webhook(&mut all, "1", WebhookArgs { enable: true, ..Default::default() }).is_err());
    assert!(notify::set_notify_nsq(&mut all, "1", NSQArgs { enable: true, ..Default::default() }).is_err());
    assert!(notify::set_notify_nats(&mut all, "1", NATSArgs { enable: true, ..Default::default() }).is_err());
    assert!(notify::set_notify_mqtt(&mut all, "1", MQTTArgs { enable: true, broker: xnet::parse_url("ftp://x.test:21").unwrap(), ..Default::default() }).is_err());
    assert!(all.values().all(HashMap::is_empty));
}

#[test]
fn a_database_target_needs_a_connection_string_that_validates() {
    let mut all = empty_config();
    let without = notify::set_notify_postgres(&mut all, "1", PostgreSQLArgs { enable: true, table: "events".into(), ..Default::default() }).unwrap_err();
    assert!(without.to_string().contains("requires"), "{without}");
    let invalid = notify::set_notify_postgres(&mut all, "1", PostgreSQLArgs { enable: true, connection_string: "host=db".into(), table: "bad table".into(), ..Default::default() }).unwrap_err();
    assert!(invalid.to_string().contains("has invalid"), "{invalid}");
    let without = notify::set_notify_my_sql(&mut all, "1", MySQLArgs { enable: true, table: "events".into(), ..Default::default() }).unwrap_err();
    assert!(without.to_string().contains("requires"), "{without}");
    let invalid = notify::set_notify_my_sql(&mut all, "1", MySQLArgs { enable: true, dsn: "no slash".into(), table: "events".into(), ..Default::default() }).unwrap_err();
    assert!(invalid.to_string().contains("has invalid"), "{invalid}");
    assert!(all.values().all(HashMap::is_empty));
}

#[test]
fn durations_are_written_the_way_go_formats_them() {
    let cases = [
        (Duration::ZERO, "0s"),
        (Duration::from_nanos(500), "500ns"),
        (Duration::from_nanos(1500), "1.5µs"),
        (Duration::from_micros(2500), "2.5ms"),
        (Duration::from_secs(90), "1m30s"),
        (Duration::from_secs(3661), "1h1m1s"),
        (Duration::from_millis(1500), "1.5s"),
    ];
    for (duration, text) in cases {
        let mut all = empty_config();
        let mqtt = MQTTArgs { enable: true, broker: xnet::parse_url("tcp://mqtt.test:1883").unwrap(), topic: "t".into(), max_reconnect_interval: duration, ..Default::default() };
        notify::set_notify_mqtt(&mut all, "1", mqtt).unwrap();
        assert_eq!(value(&all, config::NOTIFY_MQTT_SUB_SYS, "reconnect_interval"), Some(text), "{duration:?}");
    }
}

#[test]
fn every_sub_system_has_a_help_table_and_the_new_configuration_has_one_disabled_target_per_kind() {
    for help in [&*notify::HELP_WEBHOOK, &*notify::HELP_AMQP, &*notify::HELP_KAFKA, &*notify::HELP_MQTT, &*notify::HELP_POSTGRES, &*notify::HELP_MY_SQL, &*notify::HELP_NATS, &*notify::HELP_NSQ, &*notify::HELP_ES, &*notify::HELP_REDIS] {
        assert!(!help.0.is_empty());
    }
    let fresh = notify::new_config();
    assert_eq!((fresh.amqp.len(), fresh.kafka.len(), fresh.webhook.len(), fresh.redis.len(), fresh.nsq.len()), (1, 1, 1, 1, 1));
    assert!(!fresh.nats["1"].enable && !fresh.elasticsearch["1"].enable && !fresh.postgre_sql["1"].enable);
}
