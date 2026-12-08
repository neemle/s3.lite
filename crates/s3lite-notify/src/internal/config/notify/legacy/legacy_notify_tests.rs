use super::*;
use crate::internal::{config, event::target};
use crate::pkg::net::{parse_host, parse_httpurl, parse_url};
use std::collections::HashMap;
use std::time::Duration;

const NAME: &str = "archive";

fn config_for(subsystems: &[&str]) -> config::Config {
    config::Config(
        subsystems
            .iter()
            .map(|subsystem| (subsystem.to_string(), HashMap::new()))
            .collect(),
    )
}

fn expect_settings(current: &config::Config, subsystem: &str, settings: &[(&str, &str)]) {
    let entry = current.kv(subsystem, NAME);
    assert_eq!(entry.lookup(config::ENABLE), (config::ENABLE_ON.to_string(), true));
    for (key, expected) in settings {
        assert_eq!(entry.lookup(key), (expected.to_string(), true), "{subsystem} {key}");
    }
}

#[test]
fn migrating_mqtt_serializes_reconnect_intervals_with_reference_duration_units() {
    for (interval, formatted) in [
        (Duration::ZERO, "0s"),
        (Duration::from_nanos(125), "125ns"),
        (Duration::from_nanos(1_024), "1.024\u{00b5}s"),
        (Duration::from_micros(25_350), "25.35ms"),
        (Duration::from_millis(1_500), "1.5s"),
        (Duration::from_secs(125), "2m5s"),
        (Duration::from_secs(3_605), "1h0m5s"),
    ] {
        let mut current = config_for(&[config::NOTIFY_MQTT_SUB_SYS]);
        let args = target::MQTTArgs {
            enable: true,
            broker: parse_url("tcp://mqtt.example:1883").unwrap(),
            topic: "objects/created".into(),
            max_reconnect_interval: interval,
            ..Default::default()
        };

        set_notify_mqtt(&mut current, NAME, args).unwrap();

        expect_settings(&current, config::NOTIFY_MQTT_SUB_SYS, &[(target::MQTT_RECONNECT_INTERVAL, formatted)]);
    }
}

#[test]
fn migrating_broker_targets_preserves_transport_settings_and_delivery_destinations() {
    let mut current = config_for(&[
        config::NOTIFY_AMQP_SUB_SYS,
        config::NOTIFY_KAFKA_SUB_SYS,
        config::NOTIFY_MQTT_SUB_SYS,
        config::NOTIFY_NATS_SUB_SYS,
        config::NOTIFY_NSQ_SUB_SYS,
    ]);

    set_notify_amqp(&mut current, NAME, target::AMQPArgs {
        enable: true,
        url: "amqps://amqp.example:5671/archive".into(),
        exchange: "events".into(),
        exchange_type: "topic".into(),
        routing_key: "objects.created".into(),
        delivery_mode: 2,
        durable: true,
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_AMQP_SUB_SYS, &[
        (target::AMQP_URL, "amqps://amqp.example:5671/archive"),
        (target::AMQP_EXCHANGE, "events"),
        (target::AMQP_ROUTING_KEY, "objects.created"),
        (target::AMQP_DELIVERY_MODE, "2"),
        (target::AMQP_DURABLE, config::ENABLE_ON),
    ]);

    set_notify_kafka(&mut current, NAME, target::KafkaArgs {
        enable: true,
        brokers: vec![
            parse_host("kafka.example:9092").unwrap(),
            parse_host("backup.example:9093").unwrap(),
        ],
        topic: "objects".into(),
        producer: target::KafkaArgsProducer { compression: "gzip".into(), compression_level: 4 },
        tls: target::KafkaArgsTLS { enable: true, ..Default::default() },
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_KAFKA_SUB_SYS, &[
        (target::KAFKA_BROKERS, "kafka.example:9092,backup.example:9093"),
        (target::KAFKA_TOPIC, "objects"),
        (target::KAFKA_TLS, config::ENABLE_ON),
        (target::KAFKA_COMPRESSION_CODEC, "gzip"),
        (target::KAFKA_COMPRESSION_LEVEL, "4"),
    ]);

    set_notify_mqtt(&mut current, NAME, target::MQTTArgs {
        enable: true,
        broker: parse_url("ssl://mqtt.example:8883").unwrap(),
        topic: "objects/created".into(),
        qo_s: 2,
        keep_alive: Duration::from_secs(30),
        max_reconnect_interval: Duration::from_secs(3_912),
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_MQTT_SUB_SYS, &[
        (target::MQTT_BROKER, "ssl://mqtt.example:8883"),
        (target::MQTT_TOPIC, "objects/created"),
        (target::MQTT_QO_S, "2"),
        (target::MQTT_KEEP_ALIVE_INTERVAL, "30s"),
        (target::MQTT_RECONNECT_INTERVAL, "1h5m12s"),
    ]);

    set_notify_nats(&mut current, NAME, target::NATSArgs {
        enable: true,
        address: parse_host("nats.example:4222").unwrap(),
        subject: "objects.created".into(),
        user_credentials: "archive.creds".into(),
        ping_interval: 15_000_000_000,
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_NATS_SUB_SYS, &[
        (target::NATS_ADDRESS, "nats.example:4222"),
        (target::NATS_SUBJECT, "objects.created"),
        (target::NATS_USER_CREDENTIALS, "archive.creds"),
        (target::NATS_PING_INTERVAL, "15000000000"),
    ]);

    set_notify_nsq(&mut current, NAME, target::NSQArgs {
        enable: true,
        nsqd_address: parse_host("nsq.example:4150").unwrap(),
        topic: "objects-created".into(),
        queue_limit: 24,
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_NSQ_SUB_SYS, &[
        (target::NSQ_ADDRESS, "nsq.example:4150"),
        (target::NSQ_TOPIC, "objects-created"),
        (target::NSQ_QUEUE_LIMIT, "24"),
    ]);
}

#[test]
fn migrating_search_cache_and_webhook_targets_keeps_the_selected_layout_and_endpoint() {
    let mut current = config_for(&[
        config::NOTIFY_ES_SUB_SYS,
        config::NOTIFY_REDIS_SUB_SYS,
        config::NOTIFY_WEBHOOK_SUB_SYS,
    ]);

    set_notify_es(&mut current, NAME, target::ElasticsearchArgs {
        enable: true,
        url: parse_httpurl("https://search.example:9200").unwrap(),
        index: "audit".into(),
        format: "access".into(),
        username: "indexed-events".into(),
        password: "fixture-secret".into(),
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_ES_SUB_SYS, &[
        (target::ELASTIC_URL, "https://search.example:9200"),
        (target::ELASTIC_INDEX, "audit"),
        (target::ELASTIC_FORMAT, "access"),
        (target::ELASTIC_USERNAME, "indexed-events"),
    ]);

    set_notify_redis(&mut current, NAME, target::RedisArgs {
        enable: true,
        addr: parse_host("redis.example:6379").unwrap(),
        key: "archive_objects".into(),
        format: "namespace".into(),
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_REDIS_SUB_SYS, &[
        (target::REDIS_ADDRESS, "redis.example:6379"),
        (target::REDIS_KEY, "archive_objects"),
        (target::REDIS_FORMAT, "namespace"),
    ]);

    set_notify_webhook(&mut current, NAME, target::WebhookArgs {
        enable: true,
        endpoint: parse_httpurl("https://events.example/notify?tenant=archive").unwrap(),
        auth_token: "fixture-token".into(),
        queue_limit: 32,
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_WEBHOOK_SUB_SYS, &[
        (target::WEBHOOK_ENDPOINT, "https://events.example/notify?tenant=archive"),
        (target::WEBHOOK_AUTH_TOKEN, "fixture-token"),
        (target::WEBHOOK_QUEUE_LIMIT, "32"),
    ]);
}

#[test]
fn a_migrated_database_target_requires_a_connection_string_and_preserves_typed_failures() {
    let mut current = config_for(&[config::NOTIFY_MY_SQL_SUB_SYS, config::NOTIFY_POSTGRES_SUB_SYS]);
    let missing = set_notify_postgres(&mut current, NAME, target::PostgreSQLArgs {
        enable: true,
        database: "historical-events".into(),
        table: "object_index".into(),
        ..Default::default()
    }).unwrap_err();
    let missing = missing.downcast_ref::<LegacyDatabaseTargetError>().unwrap();
    assert_eq!(missing.subsystem, config::NOTIFY_POSTGRES_SUB_SYS);
    assert_eq!(missing.target, NAME);
    assert_eq!(missing.connection_key, target::POSTGRES_CONNECTION_STRING);
    assert!(!missing.invalid);
    assert!(missing.to_string().contains("requires"));

    let invalid = set_notify_my_sql(&mut current, NAME, target::MySQLArgs {
        enable: true,
        dsn: "old-secret-without-a-database-separator".into(),
        table: "event_journal".into(),
        ..Default::default()
    }).unwrap_err();
    let invalid = invalid.downcast_ref::<LegacyDatabaseTargetError>().unwrap();
    assert_eq!(invalid.subsystem, config::NOTIFY_MY_SQL_SUB_SYS);
    assert_eq!(invalid.connection_key, target::MY_SQLDSN_STRING);
    assert!(invalid.invalid);
    assert!(!invalid.to_string().contains("old-secret"));
    assert!(current.sub(config::NOTIFY_POSTGRES_SUB_SYS).is_empty());
    assert!(current.sub(config::NOTIFY_MY_SQL_SUB_SYS).is_empty());

    set_notify_postgres(&mut current, NAME, target::PostgreSQLArgs {
        enable: true,
        connection_string: "host=pg.example dbname=objects".into(),
        table: "object_index".into(),
        max_open_connections: 3,
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_POSTGRES_SUB_SYS, &[
        (target::POSTGRES_CONNECTION_STRING, "host=pg.example dbname=objects"),
        (target::POSTGRES_TABLE, "object_index"),
        (target::POSTGRES_MAX_OPEN_CONNECTIONS, "3"),
    ]);

    set_notify_my_sql(&mut current, NAME, target::MySQLArgs {
        enable: true,
        dsn: "notify@tcp(mysql.example:3306)/objects".into(),
        table: "event_journal".into(),
        format: "access".into(),
        ..Default::default()
    }).unwrap();
    expect_settings(&current, config::NOTIFY_MY_SQL_SUB_SYS, &[
        (target::MY_SQLDSN_STRING, "notify@tcp(mysql.example:3306)/objects"),
        (target::MY_SQL_TABLE, "event_journal"),
        (target::MY_SQL_FORMAT, "access"),
    ]);
}

#[test]
fn the_default_legacy_notification_targets_stay_disabled_during_migration() {
    let mut previous = super::super::new_config();
    let mut current = config_for(&[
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
    ]);
    let before = current.clone();

    set_notify_amqp(&mut current, "1", previous.amqp.remove("1").unwrap()).unwrap();
    set_notify_es(&mut current, "1", previous.elasticsearch.remove("1").unwrap()).unwrap();
    set_notify_kafka(&mut current, "1", previous.kafka.remove("1").unwrap()).unwrap();
    set_notify_mqtt(&mut current, "1", previous.mqtt.remove("1").unwrap()).unwrap();
    set_notify_my_sql(&mut current, "1", previous.my_sql.remove("1").unwrap()).unwrap();
    set_notify_nats(&mut current, "1", previous.nats.remove("1").unwrap()).unwrap();
    set_notify_nsq(&mut current, "1", previous.nsq.remove("1").unwrap()).unwrap();
    set_notify_postgres(&mut current, "1", previous.postgre_sql.remove("1").unwrap()).unwrap();
    set_notify_redis(&mut current, "1", previous.redis.remove("1").unwrap()).unwrap();
    set_notify_webhook(&mut current, "1", previous.webhook.remove("1").unwrap()).unwrap();

    assert_eq!(current, before);
}

// A target whose own settings do not validate is never written into the config store: the migration
// would otherwise hand the next start a target that the target code itself refuses to build.
#[test]
fn a_target_with_settings_that_do_not_validate_is_not_migrated() {
    let mut current = config_for(&[
        config::NOTIFY_AMQP_SUB_SYS,
        config::NOTIFY_ES_SUB_SYS,
        config::NOTIFY_KAFKA_SUB_SYS,
        config::NOTIFY_REDIS_SUB_SYS,
        config::NOTIFY_WEBHOOK_SUB_SYS,
    ]);

    let error = set_notify_kafka(&mut current, NAME, target::KafkaArgs {
        enable: true,
        topic: "objects".into(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "no broker address found");

    // A broker written as an empty string in the stored config arrives here as a blank host.
    let error = set_notify_kafka(&mut current, NAME, target::KafkaArgs {
        enable: true,
        brokers: vec![Default::default()],
        topic: "objects".into(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "invalid argument");

    let error = set_notify_amqp(&mut current, NAME, target::AMQPArgs {
        enable: true,
        url: "amqp://amqp.example:5672/".into(),
        queue_dir: "queue/objects".into(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "queueDir path should be absolute");

    let error = set_notify_es(&mut current, NAME, target::ElasticsearchArgs {
        enable: true,
        index: "audit".into(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "empty URL");

    let error = set_notify_redis(&mut current, NAME, target::RedisArgs {
        enable: true,
        format: "json".into(),
        key: "objects".into(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "unrecognized format");

    let error = set_notify_webhook(&mut current, NAME, target::WebhookArgs {
        enable: true,
        auth_token: "fixture-token".into(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "endpoint empty");

    for subsystem in [
        config::NOTIFY_AMQP_SUB_SYS,
        config::NOTIFY_ES_SUB_SYS,
        config::NOTIFY_KAFKA_SUB_SYS,
        config::NOTIFY_REDIS_SUB_SYS,
        config::NOTIFY_WEBHOOK_SUB_SYS,
    ] {
        assert!(current.sub(subsystem).is_empty(), "{subsystem} keeps nothing");
    }
}

#[test]
fn a_broker_target_with_settings_that_do_not_validate_is_not_migrated() {
    let mut current = config_for(&[config::NOTIFY_MQTT_SUB_SYS, config::NOTIFY_NATS_SUB_SYS, config::NOTIFY_NSQ_SUB_SYS]);

    let error = set_notify_nsq(&mut current, NAME, target::NSQArgs {
        enable: true,
        topic: "objects-created".into(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "empty nsqdAddress");

    let error = set_notify_nats(&mut current, NAME, target::NATSArgs {
        enable: true,
        address: parse_host("nats.example:4222").unwrap(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "empty subject");

    // An empty broker string in the stored config arrives here as a blank URL, which names no protocol
    // the target can speak.
    let error = set_notify_mqtt(&mut current, NAME, target::MQTTArgs {
        enable: true,
        topic: "objects/created".into(),
        ..Default::default()
    })
    .unwrap_err();
    assert_eq!(error.to_string(), "unknown protocol in broker address");

    for subsystem in [config::NOTIFY_MQTT_SUB_SYS, config::NOTIFY_NATS_SUB_SYS, config::NOTIFY_NSQ_SUB_SYS] {
        assert!(current.sub(subsystem).is_empty(), "{subsystem} keeps nothing");
    }
}

// A database target is migrated only when a connection string is stored and the settings validate;
// the two failures are different typed errors.
#[test]
fn a_database_target_with_a_connection_string_and_invalid_settings_reports_the_invalid_settings() {
    let mut current = config_for(&[config::NOTIFY_MY_SQL_SUB_SYS, config::NOTIFY_POSTGRES_SUB_SYS]);

    let error = set_notify_my_sql(&mut current, NAME, target::MySQLArgs {
        enable: true,
        dsn: "notify@tcp(mysql.example:3306)/objects".into(),
        table: "event_journal".into(),
        format: "json".into(),
        ..Default::default()
    })
    .unwrap_err();
    let invalid = error.downcast_ref::<LegacyDatabaseTargetError>().unwrap();
    assert_eq!(invalid.subsystem, config::NOTIFY_MY_SQL_SUB_SYS);
    assert_eq!(invalid.connection_key, target::MY_SQLDSN_STRING);
    assert!(invalid.invalid);

    let error = set_notify_postgres(&mut current, NAME, target::PostgreSQLArgs {
        enable: true,
        connection_string: "host=pg.example dbname=objects".into(),
        table: "public.event_journal".into(),
        ..Default::default()
    })
    .unwrap_err();
    let invalid = error.downcast_ref::<LegacyDatabaseTargetError>().unwrap();
    assert_eq!(invalid.subsystem, config::NOTIFY_POSTGRES_SUB_SYS);
    assert_eq!(invalid.connection_key, target::POSTGRES_CONNECTION_STRING);
    assert!(invalid.invalid);

    assert!(current.sub(config::NOTIFY_MY_SQL_SUB_SYS).is_empty());
    assert!(current.sub(config::NOTIFY_POSTGRES_SUB_SYS).is_empty());
}

// A legacy MySQL target without a connection string is not migrated: the migration names the missing setting
// instead of writing a target that could never connect. The MySQL helper checks its own settings, so this
// refusal is the missing-connection error and not the invalid-settings one.
#[test]
fn a_migrated_mysql_target_without_a_connection_string_is_refused() {
    let mut current = config_for(&[config::NOTIFY_MY_SQL_SUB_SYS]);

    let error = set_notify_my_sql(&mut current, NAME, target::MySQLArgs {
        enable: true,
        table: "event_journal".into(),
        ..Default::default()
    })
    .unwrap_err();

    let missing = error.downcast_ref::<LegacyDatabaseTargetError>().unwrap();
    assert_eq!(missing.subsystem, config::NOTIFY_MY_SQL_SUB_SYS);
    assert_eq!(missing.target, NAME);
    assert_eq!(missing.connection_key, target::MY_SQLDSN_STRING);
    assert!(!missing.invalid, "the connection string is missing, not unparsable");
    assert!(missing.to_string().contains("requires"));
    assert!(current.sub(config::NOTIFY_MY_SQL_SUB_SYS).is_empty(), "a refused migration writes no target");
}
