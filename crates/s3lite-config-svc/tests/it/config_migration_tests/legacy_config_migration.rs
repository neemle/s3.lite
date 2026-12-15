use super::{ServerConfigV33, config, upgrade_to_latest_version};

#[test]
fn earlier_config_versions_receive_their_original_default_groups() {
    let mut v29 = ServerConfigV33 { version: "29".into(), ..Default::default() };
    upgrade_to_latest_version(&mut v29);
    assert_eq!(v29.version, "33");
    assert!(!v29.compression.enabled && !v29.compression.extensions.is_empty() && !v29.compression.mime_types.is_empty());

    let mut v30 = ServerConfigV33 { version: "30".into(), ..Default::default() };
    upgrade_to_latest_version(&mut v30);
    assert_eq!(v30.version, "33");
    assert!(v30.policy.opa.url.is_some());
    assert!(v30.policy.opa.auth_token.is_empty());

    let mut v31 = ServerConfigV33 { version: "31".into(), ..Default::default() };
    upgrade_to_latest_version(&mut v31);
    assert_eq!(v31.version, "33");
    assert!(!v31.notify.nsq["1"].enable);
}


const TARGET_ID: &str = "events";

fn add_logger_targets(previous: &mut ServerConfigV33) {
    use s3lite_kernel::domain::kernel::net::parse_httpurl;

    let webhook = s3lite_config_svc::internal::logger::target::http::Config {
        enabled: true,
        endpoint: Some(parse_httpurl("https://logs.example/events").unwrap()),
        ..Default::default()
    };
    previous.logger.http.insert(TARGET_ID.into(), webhook.clone());
    previous.logger.audit_webhook.insert(TARGET_ID.into(), webhook);
}

fn add_queue_targets(previous: &mut ServerConfigV33) {
    use s3lite_kernel::domain::kernel::net::{parse_host, parse_httpurl, parse_url};
    use s3lite_notify::internal::event::target;

    let broker = || parse_host("broker.example:9092").unwrap();
    previous.notify.amqp.insert(TARGET_ID.into(), target::AMQPArgs {
        enable: true, url: "amqp://broker.example:5672".into(), ..Default::default()
    });
    previous.notify.kafka.insert(TARGET_ID.into(), target::KafkaArgs {
        enable: true, brokers: vec![broker()], topic: "events".into(), ..Default::default()
    });
    previous.notify.mqtt.insert(TARGET_ID.into(), target::MQTTArgs {
        enable: true, broker: parse_url("tcp://broker.example:1883").unwrap(), topic: "events".into(), ..Default::default()
    });
    previous.notify.nats.insert(TARGET_ID.into(), target::NATSArgs {
        enable: true, address: parse_host("broker.example:4222").unwrap(), subject: "events".into(), ..Default::default()
    });
    previous.notify.nsq.insert(TARGET_ID.into(), target::NSQArgs {
        enable: true, nsqd_address: parse_host("broker.example:4150").unwrap(), topic: "events".into(), ..Default::default()
    });
    previous.notify.webhook.insert(TARGET_ID.into(), target::WebhookArgs {
        enable: true, endpoint: parse_httpurl("https://logs.example/events").unwrap(), ..Default::default()
    });
}

fn add_database_targets(previous: &mut ServerConfigV33) {
    use s3lite_kernel::domain::kernel::net::{parse_host, parse_httpurl};
    use s3lite_notify::internal::event::target;

    let access = || "access".to_string();
    previous.notify.elasticsearch.insert(TARGET_ID.into(), target::ElasticsearchArgs {
        enable: true, format: access(), index: "events".into(),
        url: parse_httpurl("https://search.example:9200").unwrap(), ..Default::default()
    });
    previous.notify.my_sql.insert(TARGET_ID.into(), target::MySQLArgs {
        enable: true, format: access(), dsn: "events@tcp(db.example:3306)/events".into(),
        table: "events".into(), ..Default::default()
    });
    previous.notify.postgre_sql.insert(TARGET_ID.into(), target::PostgreSQLArgs {
        enable: true, format: access(), connection_string: "host=db.example port=5432 dbname=events user=events".into(),
        table: "events".into(), ..Default::default()
    });
    previous.notify.redis.insert(TARGET_ID.into(), target::RedisArgs {
        enable: true, format: access(), addr: parse_host("broker.example:6379").unwrap(), key: "events".into(), ..Default::default()
    });
}

#[test]
fn migration_preserves_the_enabled_legacy_logger_and_notification_targets() {
    let mut previous = ServerConfigV33::default();
    add_logger_targets(&mut previous);
    add_queue_targets(&mut previous);
    add_database_targets(&mut previous);

    let migrated = s3lite_config_svc::migrate_to_current_config(&previous).unwrap();
    for (subsystem, key, expected) in [
        (config::LOGGER_WEBHOOK_SUB_SYS, "endpoint", "https://logs.example/events"),
        (config::AUDIT_WEBHOOK_SUB_SYS, "endpoint", "https://logs.example/events"),
        (config::NOTIFY_AMQP_SUB_SYS, "url", "amqp://broker.example:5672"),
        (config::NOTIFY_ES_SUB_SYS, "index", "events"),
        (config::NOTIFY_KAFKA_SUB_SYS, "topic", "events"),
        (config::NOTIFY_MQTT_SUB_SYS, "topic", "events"),
        (config::NOTIFY_MY_SQL_SUB_SYS, "table", "events"),
        (config::NOTIFY_NATS_SUB_SYS, "subject", "events"),
        (config::NOTIFY_NSQ_SUB_SYS, "topic", "events"),
        (config::NOTIFY_POSTGRES_SUB_SYS, "table", "events"),
        (config::NOTIFY_REDIS_SUB_SYS, "key", "events"),
        (config::NOTIFY_WEBHOOK_SUB_SYS, "endpoint", "https://logs.example/events"),
    ] {
        let target = migrated.kv(subsystem, TARGET_ID);
        assert_eq!(target.get_value(config::ENABLE), config::ENABLE_ON, "{subsystem}");
        assert_eq!(target.get_value(key), expected, "{subsystem}");
    }
}

#[test]
fn migration_reports_each_legacy_database_target_that_needs_a_connection_string() {
    use s3lite_notify::internal::{config::notify::LegacyDatabaseTargetError, event::target};

    let mut previous = ServerConfigV33::default();
    previous.notify.my_sql.insert("mysql".into(), target::MySQLArgs {
        enable: true, format: "access".into(), table: "events".into(), ..Default::default()
    });
    let error = s3lite_config_svc::migrate_to_current_config(&previous).unwrap_err();
    assert!(s3lite_errkit::find::<_, LegacyDatabaseTargetError>(&error).is_some());
    assert!(error.to_string().contains(config::NOTIFY_MY_SQL_SUB_SYS));

    previous.notify.my_sql.clear();
    previous.notify.postgre_sql.insert("postgres".into(), target::PostgreSQLArgs {
        enable: true, format: "access".into(), table: "events".into(), ..Default::default()
    });
    let error = s3lite_config_svc::migrate_to_current_config(&previous).unwrap_err();
    assert!(s3lite_errkit::find::<_, LegacyDatabaseTargetError>(&error).is_some());
    assert!(error.to_string().contains(config::NOTIFY_POSTGRES_SUB_SYS));
}
