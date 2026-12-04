use super::{
    DEFAULT_MY_SQLKVS, DEFAULT_NATSKVS, DEFAULT_POSTGRES_KVS, TargetEnv, get_notify_nats,
    mysql_args_from, psql_args_from,
};

#[test]
fn configured_nats_ping_accepts_durations_and_legacy_nanoseconds() {
    let id = "unit-ping-interval";
    for (setting, nanos) in [
        ("25s", 25_000_000_000),
        ("1d2h", 93_600_000_000_000),
        ("25000000000", 25_000_000_000),
    ] {
        let mut kvs = DEFAULT_NATSKVS.clone();
        kvs.set("enable", "on");
        kvs.set("address", "broker.example:4222");
        kvs.set("subject", "objects.created");
        kvs.set("ping_interval", setting);
        let args = get_notify_nats(&[(id.to_owned(), kvs)].into(), None).unwrap();

        assert_eq!(args[id].ping_interval, nanos, "{setting}");
    }
}

#[test]
fn mysql_connection_limits_must_fit_the_target_setting() {
    let mut kvs = DEFAULT_MY_SQLKVS.clone();
    kvs.set("dsn_string", "archive@tcp(mysql.example:3306)/events");
    kvs.set("table", "events");
    for limit in ["4294967296", "-4294967296"] {
        kvs.set("max_open_connections", limit);
        assert!(mysql_args_from(&TargetEnv::new("unit-mysql-limit", &kvs)).is_err(), "{limit}");
    }
    kvs.set("max_open_connections", "12");
    let args = mysql_args_from(&TargetEnv::new("unit-mysql-limit", &kvs)).unwrap();
    assert_eq!(args.max_open_connections, 12);
}

#[test]
fn postgres_connection_limits_must_fit_the_target_setting() {
    let mut kvs = DEFAULT_POSTGRES_KVS.clone();
    kvs.set("connection_string", "host=postgres.example dbname=events");
    kvs.set("table", "events");
    for limit in ["4294967296", "-4294967296"] {
        kvs.set("max_open_connections", limit);
        assert!(psql_args_from(&TargetEnv::new("unit-postgres-limit", &kvs)).is_err(), "{limit}");
    }
    kvs.set("max_open_connections", "12");
    let args = psql_args_from(&TargetEnv::new("unit-postgres-limit", &kvs)).unwrap();
    assert_eq!(args.max_open_connections, 12);
}

use super::{
    DEFAULT_AMQPKVS, DEFAULT_ESKVS, DEFAULT_NSQKVS,
    DEFAULT_REDIS_KVS, DEFAULT_WEBHOOK_KVS, amqp091_parse_uri, get_notify_amqp, get_notify_es,
    get_notify_nsq, get_notify_postgres, get_notify_redis, get_notify_webhook,
};
use crate::internal::config::notify::parse::constants::DEFAULT_MQTTKVS;
use crate::internal::config::{self, KVS};
use crate::internal::config::notify::parse::targets_kafka::get_notify_mqtt;
use crate::internal::event::target;
use s3lite_kernel::pkg::env;
use std::collections::HashMap;

// One saved target entry, enabled, with the given settings on top of the defaults of its kind.
fn entry(defaults: &KVS, settings: &[(&str, &str)]) -> KVS {
    let mut entry = defaults.clone();
    entry.set(config::ENABLE, config::ENABLE_ON);
    for (key, value) in settings {
        entry.set(key, value);
    }
    entry
}

fn saved(defaults: &KVS, settings: &[(&str, &str)]) -> HashMap<String, KVS> {
    HashMap::from([("unit-rejected".to_string(), entry(defaults, settings))])
}

// Every setting of an MQTT target is parsed before the target is built; each refusal is the parser
// of that setting answering, not a later check.
#[test]
fn an_mqtt_target_with_unparsable_settings_is_refused_setting_by_setting() {
    let _guard = env::lock_set_env();

    let error = get_notify_mqtt(&saved(&DEFAULT_MQTTKVS, &[(target::MQTT_BROKER, "http://")]), None).err().unwrap();
    assert!(error.to_string().contains("scheme appears with empty host"), "{error}");

    let error = get_notify_mqtt(&saved(&DEFAULT_MQTTKVS, &[(target::MQTT_RECONNECT_INTERVAL, "tomorrow")]), None).err().unwrap();
    assert!(error.to_string().contains("tomorrow"), "{error}");

    let error = get_notify_mqtt(&saved(&DEFAULT_MQTTKVS, &[(target::MQTT_KEEP_ALIVE_INTERVAL, "tomorrow")]), None).err().unwrap();
    assert!(error.to_string().contains("tomorrow"), "{error}");

    let error = get_notify_mqtt(&saved(&DEFAULT_MQTTKVS, &[(target::MQTT_QUEUE_LIMIT, "many")]), None).err().unwrap();
    assert_eq!(error.to_string(), "invalid digit found in string");

    // The quality of service is a byte: a value outside it is refused before any other MQTT setting is read.
    let error = get_notify_mqtt(&saved(&DEFAULT_MQTTKVS, &[(target::MQTT_QO_S, "999")]), None).err().unwrap();
    assert_eq!(error.to_string(), "number too large to fit in target type");
}

#[test]
fn a_nats_target_with_unparsable_settings_is_refused_setting_by_setting() {
    let _guard = env::lock_set_env();

    let error = get_notify_nats(&saved(&DEFAULT_NATSKVS, &[]), None).err().unwrap();
    assert_eq!(error.to_string(), "invalid argument");

    let error = get_notify_nats(&saved(&DEFAULT_NATSKVS, &[(target::NATS_ADDRESS, "queue.example:4222"), (target::NATS_PING_INTERVAL, "tomorrow")]), None).err().unwrap();
    assert!(error.to_string().contains("tomorrow"), "{error}");

    let error = get_notify_nats(&saved(&DEFAULT_NATSKVS, &[(target::NATS_ADDRESS, "queue.example:4222"), (target::NATS_QUEUE_LIMIT, "many")]), None).err().unwrap();
    assert_eq!(error.to_string(), "invalid digit found in string");

    let error = get_notify_nats(&saved(&DEFAULT_NATSKVS, &[(target::NATS_ADDRESS, "queue.example:4222")]), None).err().unwrap();
    assert_eq!(error.to_string(), "empty subject");
}

#[test]
fn an_nsq_target_with_unparsable_settings_is_refused_setting_by_setting() {
    let _guard = env::lock_set_env();

    let error = get_notify_nsq(&saved(&DEFAULT_NSQKVS, &[])).err().unwrap();
    assert_eq!(error.to_string(), "invalid argument");

    let error = get_notify_nsq(&saved(&DEFAULT_NSQKVS, &[(target::NSQ_ADDRESS, "nsq.example:4150"), (target::NSQ_QUEUE_LIMIT, "many")])).err().unwrap();
    assert_eq!(error.to_string(), "invalid digit found in string");
}

#[test]
fn a_redis_target_with_unparsable_settings_is_refused_setting_by_setting() {
    let _guard = env::lock_set_env();

    let error = get_notify_redis(&saved(&DEFAULT_REDIS_KVS, &[])).err().unwrap();
    assert_eq!(error.to_string(), "invalid argument");

    let error = get_notify_redis(&saved(&DEFAULT_REDIS_KVS, &[(target::REDIS_ADDRESS, "cache.example:6379")])).err().unwrap();
    assert_eq!(error.to_string(), "empty key");
}

// The queue limit of the webhook, elasticsearch and postgres targets is stored as a signed number and
// must fit the unsigned limit the target keeps.
#[test]
fn a_queue_limit_that_is_not_a_number_or_is_negative_is_refused_by_the_target_that_reads_it() {
    let _guard = env::lock_set_env();

    let error = get_notify_webhook(&saved(&DEFAULT_WEBHOOK_KVS, &[(target::WEBHOOK_ENDPOINT, "https://events.example/notify"), (target::WEBHOOK_QUEUE_LIMIT, "many")]), None).err().unwrap();
    assert_eq!(error.to_string(), "invalid digit found in string");

    let error = get_notify_webhook(&saved(&DEFAULT_WEBHOOK_KVS, &[(target::WEBHOOK_ENDPOINT, "https://events.example/notify"), (target::WEBHOOK_QUEUE_LIMIT, "-1")]), None).err().unwrap();
    assert_eq!(error.to_string(), "queue limit cannot be negative");

    let error = get_notify_es(&saved(&DEFAULT_ESKVS, &[(target::ELASTIC_URL, "https://search.example:9200"), (target::ELASTIC_QUEUE_LIMIT, "-1")]), None).err().unwrap();
    assert_eq!(error.to_string(), "queue limit cannot be negative");

    let error = psql_args_from(&TargetEnv::new("unit-postgres-limit", &entry(&DEFAULT_POSTGRES_KVS, &[(target::POSTGRES_QUEUE_LIMIT, "many")]))).err().unwrap();
    assert_eq!(error.to_string(), "invalid digit found in string");
}

#[test]
fn a_postgres_target_without_a_table_name_is_refused() {
    let _guard = env::lock_set_env();

    let error = get_notify_postgres(&saved(&DEFAULT_POSTGRES_KVS, &[(target::POSTGRES_CONNECTION_STRING, "host=pg.example dbname=objects")])).err().unwrap();
    assert_eq!(error.to_string(), "empty table name");
}

#[test]
fn a_webhook_target_with_unparsable_settings_is_refused_setting_by_setting() {
    let _guard = env::lock_set_env();

    let error = get_notify_webhook(&saved(&DEFAULT_WEBHOOK_KVS, &[(target::WEBHOOK_ENDPOINT, "redis://cache.example:6379")]), None).err().unwrap();
    assert!(error.to_string().contains("unexpected scheme found redis"), "{error}");

    let error = get_notify_webhook(
        &saved(&DEFAULT_WEBHOOK_KVS, &[(target::WEBHOOK_ENDPOINT, "https://events.example/notify"), (target::WEBHOOK_CLIENT_CERT, "/etc/tls/client.crt")]),
        None,
    )
    .err().unwrap();
    assert_eq!(error.to_string(), "cert and key must be specified as a pair");
}

#[test]
fn an_elasticsearch_target_with_unparsable_settings_is_refused_setting_by_setting() {
    let _guard = env::lock_set_env();

    let error = get_notify_es(&saved(&DEFAULT_ESKVS, &[(target::ELASTIC_URL, "redis://cache.example:6379")]), None).err().unwrap();
    assert!(error.to_string().contains("unexpected scheme found redis"), "{error}");

    let error = get_notify_es(&saved(&DEFAULT_ESKVS, &[(target::ELASTIC_URL, "https://search.example:9200")]), None).err().unwrap();
    assert_eq!(error.to_string(), "empty index value");
}

// The AMQP url is read as a URI first, then the two numbers, and only then the settings of the exchange.
#[test]
fn an_amqp_target_with_unparsable_settings_is_refused_setting_by_setting() {
    let _guard = env::lock_set_env();

    let error = get_notify_amqp(&saved(&DEFAULT_AMQPKVS, &[(target::AMQP_URL, "amqp://amqp.example:5672/"), (target::AMQP_DELIVERY_MODE, "many")])).err().unwrap();
    assert_eq!(error.to_string(), "invalid digit found in string");

    let error = get_notify_amqp(&saved(&DEFAULT_AMQPKVS, &[(target::AMQP_URL, "amqp://amqp.example:5672/"), (target::AMQP_QUEUE_LIMIT, "many")])).err().unwrap();
    assert_eq!(error.to_string(), "invalid digit found in string");

    let error = get_notify_amqp(&saved(&DEFAULT_AMQPKVS, &[(target::AMQP_URL, "amqp://amqp.example:5672/"), (target::AMQP_QUEUE_DIR, "queue/objects")])).err().unwrap();
    assert_eq!(error.to_string(), "queueDir path should be absolute");

    let error = amqp091_parse_uri("amqp://amqp.example:not-a-port/").err().unwrap();
    assert!(error.to_string().contains("invalid port number"), "{error}");
}

use super::get_notify_my_sql;

// A saved target that is switched off never reaches the settings parser of its kind: the parser of every kind
// skips it, so a disabled target cannot break the notification settings of the other targets of the same kind.
#[test]
fn a_disabled_saved_target_is_skipped_by_the_parser_of_every_kind() {
    let _guard = env::lock_set_env();

    let off = |defaults: &KVS| -> HashMap<String, KVS> {
        let mut entry = defaults.clone();
        entry.set(config::ENABLE, config::ENABLE_OFF);
        HashMap::from([("unit-off".to_string(), entry)])
    };

    assert!(get_notify_amqp(&off(&DEFAULT_AMQPKVS)).unwrap().is_empty(), "amqp");
    assert!(get_notify_es(&off(&DEFAULT_ESKVS), None).unwrap().is_empty(), "elasticsearch");
    assert!(get_notify_mqtt(&off(&DEFAULT_MQTTKVS), None).unwrap().is_empty(), "mqtt");
    assert!(get_notify_my_sql(&off(&DEFAULT_MY_SQLKVS)).unwrap().is_empty(), "mysql");
    assert!(get_notify_nats(&off(&DEFAULT_NATSKVS), None).unwrap().is_empty(), "nats");
    assert!(get_notify_nsq(&off(&DEFAULT_NSQKVS)).unwrap().is_empty(), "nsq");
    assert!(get_notify_postgres(&off(&DEFAULT_POSTGRES_KVS)).unwrap().is_empty(), "postgres");
    assert!(get_notify_redis(&off(&DEFAULT_REDIS_KVS)).unwrap().is_empty(), "redis");
    assert!(get_notify_webhook(&off(&DEFAULT_WEBHOOK_KVS), None).unwrap().is_empty(), "webhook");
}

// The settings of a MySQL target are read first and the target then checks the result itself: a table it is
// asked to write is named, and a layout it cannot produce is refused by that check, not by the reader.
#[test]
fn a_mysql_target_with_unparsable_settings_is_refused_setting_by_setting() {
    let _guard = env::lock_set_env();

    let error = get_notify_my_sql(&saved(&DEFAULT_MY_SQLKVS, &[(target::MY_SQL_TABLE, "events"), (target::MY_SQL_QUEUE_LIMIT, "many")])).err().unwrap();
    assert_eq!(error.to_string(), "invalid digit found in string");

    let error = get_notify_my_sql(&saved(&DEFAULT_MY_SQLKVS, &[(target::MY_SQLDSN_STRING, "archive@tcp(mysql.example:3306)/events")])).err().unwrap();
    assert_eq!(error.to_string(), "table unspecified");

    let error = get_notify_my_sql(&saved(&DEFAULT_MY_SQLKVS, &[(target::MY_SQLDSN_STRING, "archive@tcp(mysql.example:3306)/events"), (target::MY_SQL_TABLE, "events"), (target::MY_SQL_FORMAT, "parquet")])).err().unwrap();
    assert_eq!(error.to_string(), "unrecognized format");

    let error = get_notify_my_sql(&saved(&DEFAULT_MY_SQLKVS, &[(target::MY_SQLDSN_STRING, "archive@tcp(mysql.example:3306)/events"), (target::MY_SQL_TABLE, "events"), (target::MY_SQL_QUEUE_DIR, "queue/objects")])).err().unwrap();
    assert_eq!(error.to_string(), "queueDir path should be absolute");
}
