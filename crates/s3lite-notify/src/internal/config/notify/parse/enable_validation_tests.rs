use super::{DEFAULT_KAFKA_KVS, fetch_enabled_targets, fetch_sub_sys_targets, get_notify_kafka};
use crate::internal::config::notify::parse::constants::{DEFAULT_AMQPKVS, DEFAULT_ESKVS, DEFAULT_MY_SQLKVS, DEFAULT_MQTTKVS, DEFAULT_NATSKVS, DEFAULT_NSQKVS, DEFAULT_POSTGRES_KVS, DEFAULT_REDIS_KVS, DEFAULT_WEBHOOK_KVS};
use crate::internal::{config, event::target};
use s3lite_kernel::pkg::env;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn an_enabled_notification_rejects_unknown_keys_with_any_supported_true_spelling() {
    let _guard = env::lock_set_env();
    let subsystem = config::NOTIFY_KAFKA_SUB_SYS;
    for enabled in ["on", "true", "ON", "enabled", "1"] {
        let mut settings = DEFAULT_KAFKA_KVS.clone();
        settings.set(config::ENABLE, enabled);
        settings.set(target::KAFKA_BROKERS, "kafka.example:9092");
        settings.set(target::KAFKA_TOPIC, "events");
        settings.set("topci", "archive");
        let cfg = config::Config(HashMap::from([(
            subsystem.to_string(),
            HashMap::from([("unit-enabled-spelling".into(), settings)]),
        )]));

        let result = fetch_sub_sys_targets(&CancellationToken::new(), &cfg, subsystem, None).await;

        let message = result.err().unwrap_or_else(|| panic!("unknown key was accepted with enable={enabled}")).to_string();
        assert!(message.contains("topci"), "{message}");
    }
}

// The parser of every kind of target runs when its sub-system is fetched: a saved target whose setting
// does not parse is refused by that parser, before any target object is built.
#[tokio::test]
async fn a_saved_target_of_every_sub_system_is_refused_by_the_parser_of_its_kind() {
    let _guard = env::lock_set_env();

    for (subsystem, defaults, settings, refusal) in [
        (config::NOTIFY_AMQP_SUB_SYS, &DEFAULT_AMQPKVS, &[
            (target::AMQP_URL, "amqp://amqp.example:5672/"),
            (target::AMQP_DELIVERY_MODE, "many"),
        ][..], "invalid digit found in string"),
        (config::NOTIFY_ES_SUB_SYS, &DEFAULT_ESKVS, &[
            (target::ELASTIC_URL, "redis://cache.example:6379"),
        ][..], "unexpected scheme found redis"),
        (config::NOTIFY_MQTT_SUB_SYS, &DEFAULT_MQTTKVS, &[
            (target::MQTT_QO_S, "999"),
        ][..], "number too large to fit in target type"),
        (config::NOTIFY_MY_SQL_SUB_SYS, &DEFAULT_MY_SQLKVS, &[
            (target::MY_SQL_QUEUE_LIMIT, "many"),
        ][..], "invalid digit found in string"),
        (config::NOTIFY_NATS_SUB_SYS, &DEFAULT_NATSKVS, &[][..], "invalid argument"),
        (config::NOTIFY_NSQ_SUB_SYS, &DEFAULT_NSQKVS, &[][..], "invalid argument"),
        (config::NOTIFY_POSTGRES_SUB_SYS, &DEFAULT_POSTGRES_KVS, &[
            (target::POSTGRES_CONNECTION_STRING, "host=pg.example dbname=objects"),
        ][..], "empty table name"),
        (config::NOTIFY_REDIS_SUB_SYS, &DEFAULT_REDIS_KVS, &[
            (target::REDIS_ADDRESS, "cache.example:6379"),
        ][..], "empty key"),
        (config::NOTIFY_WEBHOOK_SUB_SYS, &DEFAULT_WEBHOOK_KVS, &[][..], "unexpected scheme found "),
    ] {
        let mut entry = (*defaults).clone();
        entry.set(config::ENABLE, config::ENABLE_ON);
        for (key, value) in settings {
            entry.set(key, value);
        }
        let cfg = config::Config(HashMap::from([(
            subsystem.to_string(),
            HashMap::from([("unit-unparsable".into(), entry)]),
        )]));

        let message = fetch_sub_sys_targets(&CancellationToken::new(), &cfg, subsystem, None)
            .await
            .err()
            .unwrap_or_else(|| panic!("{subsystem} accepted an unparsable target"))
            .to_string();
        assert_eq!(message, refusal, "{subsystem}");
    }
}

// One broken sub-system aborts the whole call: the caller gets no target list at all, not a list
// missing only the broken kind.
#[tokio::test]
async fn one_unparsable_notification_sub_system_aborts_the_whole_target_list() {
    let _guard = env::lock_set_env();

    let mut entry = DEFAULT_WEBHOOK_KVS.clone();
    entry.set(config::ENABLE, config::ENABLE_ON);
    let cfg = config::Config(HashMap::from([(
        config::NOTIFY_WEBHOOK_SUB_SYS.to_string(),
        HashMap::from([("unit-broken".into(), entry)]),
    )]));

    let message = fetch_enabled_targets(&CancellationToken::new(), &cfg, None).await.err().unwrap().to_string();

    assert_eq!(message, "unexpected scheme found ");
}

// The batch commit timeout of kafka is a duration, not a number of nanoseconds like the NATS ping.
#[test]
fn a_kafka_batch_commit_timeout_that_is_not_a_duration_is_refused() {
    let _guard = env::lock_set_env();

    let mut entry = DEFAULT_KAFKA_KVS.clone();
    entry.set(config::ENABLE, config::ENABLE_ON);
    entry.set(target::KAFKA_BROKERS, "kafka.example:9092");
    entry.set(target::KAFKA_BATCH_COMMIT_TIMEOUT, "tomorrow");

    let message = get_notify_kafka(&HashMap::from([("unit-kafka-timeout".to_string(), entry)])).err().unwrap().to_string();

    assert!(message.contains("tomorrow"), "{message}");
}

#[tokio::test]
async fn a_fetch_without_a_transport_builds_the_amqp_elasticsearch_and_mysql_targets() {
    let _guard = env::lock_set_env();

    // a kind that the build leaves out refuses its targets (tests/it/disabled_kinds.rs)
    let kinds: &[(&str, &config::KVS, &[(&str, &str)])] = &[
        #[cfg(feature = "amqp")]
        (config::NOTIFY_AMQP_SUB_SYS, &*DEFAULT_AMQPKVS, &[(target::AMQP_URL, "amqp://rabbit.example:5672/events")][..]),
        #[cfg(feature = "elasticsearch")]
        (config::NOTIFY_ES_SUB_SYS, &*DEFAULT_ESKVS, &[(target::ELASTIC_URL, "https://index.example:9200"), (target::ELASTIC_INDEX, "event_journal")][..]),
        #[cfg(feature = "mysql")]
        (config::NOTIFY_MY_SQL_SUB_SYS, &*DEFAULT_MY_SQLKVS, &[(target::MY_SQLDSN_STRING, "archive@tcp(mysql.example:3306)/events"), (target::MY_SQL_TABLE, "object_log")][..]),
    ];
    for &(subsystem, defaults, settings) in kinds {
        let mut entry = defaults.clone();
        entry.set(config::ENABLE, config::ENABLE_ON);
        for &(key, value) in settings {
            entry.set(key, value);
        }
        let cfg = config::Config(HashMap::from([(subsystem.to_string(), HashMap::from([("plain".to_string(), entry)]))]));

        let targets = fetch_sub_sys_targets(&CancellationToken::new(), &cfg, subsystem, None).await.unwrap();

        let ids: Vec<String> = targets.iter().map(|target| target.id().id).collect();
        assert_eq!(ids, ["plain"], "{subsystem}");
        for target in &targets {
            target.close().unwrap();
        }
    }
}
