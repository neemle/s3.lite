use super::*;

#[test]
fn the_default_legacy_notification_targets_stay_disabled_during_migration() {
    let mut previous = super::super::super::new_config();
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
