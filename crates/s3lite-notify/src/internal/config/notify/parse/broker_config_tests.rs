use super::super::constants::{DEFAULT_AMQPKVS, DEFAULT_NSQKVS};
use super::{DEFAULT_KAFKA_KVS, DEFAULT_MQTTKVS, get_notify_amqp, get_notify_kafka, get_notify_mqtt, get_notify_nsq};
use crate::internal::config::{self, KVS};
use crate::internal::event::target;
use s3lite_kernel::pkg::{env, envname};
use std::collections::HashMap;
use std::time::Duration;

#[tokio::test]
async fn subsystem_check_validates_saved_settings_only_when_the_destination_is_enabled() {
    let _guard = env::lock_set_env();
    let subsystem = config::NOTIFY_KAFKA_SUB_SYS;
    let cancel = tokio_util::sync::CancellationToken::new();
    let mut settings = DEFAULT_KAFKA_KVS.clone();
    settings.set(config::ENABLE, config::ENABLE_OFF);
    settings.set("brokerss", "kafka.example:9092");
    let mut cfg = config::Config(HashMap::from([(
        subsystem.to_string(),
        HashMap::from([(config::DEFAULT.to_string(), settings)]),
    )]));

    super::test_sub_sys_notification_targets(&cancel, None, &cfg, subsystem, None).await.unwrap();
    cfg.get_mut(subsystem).unwrap().insert(
        config::DEFAULT.to_string(),
        KVS(vec![super::k_vp("brokerss", "kafka.example:9092")]),
    );
    let missing_enable = super::test_sub_sys_notification_targets(&cancel, None, &cfg, subsystem, None).await.unwrap_err();
    assert!(missing_enable.to_string().contains("ParseBool"));
    cfg.get_mut(subsystem).unwrap().get_mut(config::DEFAULT).unwrap().set(config::ENABLE, config::ENABLE_ON);

    let error = super::test_sub_sys_notification_targets(&cancel, None, &cfg, subsystem, None).await.unwrap_err();
    assert!(error.to_string().contains("brokerss"));
}

#[test]
fn a_notification_diagnostic_is_recorded_under_its_target_name() {
    let id = "notification-config-diagnostic-test";
    let context = s3lite_ctx::Ctx::background();
    let failure = anyhow::anyhow!("notification destination rejected its settings");

    super::log_once_if(&context, Some(&failure), id, &[]);

    let recorded = crate::internal::logger::LOG_ONCE.id_map.lock().remove(id);
    assert_eq!(recorded.as_deref(), Some("notification destination rejected its settings"));
}

#[test]
fn nats_prefers_the_current_credentials_key_when_a_legacy_key_is_also_present() {
    let name = "unit-credentials-keys";
    let _guard = env::lock_set_env();
    let settings = enabled(&super::super::constants::DEFAULT_NATSKVS, &[
        (target::NATS_ADDRESS, "queue.example:4222"),
        (target::NATS_SUBJECT, "events"),
        (target::NATS_USER_CREDENTIALS, "/etc/nats/current.creds"),
        (super::LEGACY_NATS_USER_CREDENTIALS_KEY, "/etc/nats/previous.creds"),
    ]);
    let entries = HashMap::from([(name.to_string(), settings)]);

    let args = super::get_notify_nats(&entries, None).unwrap();

    assert_eq!(args[name].user_credentials, "/etc/nats/current.creds");
}

#[test]
fn amqp_settings_preserve_encoded_vhosts_credentials_and_connection_options() {
    let _guard = env::lock_set_env();
    for (endpoint, expected) in [
        ("amqp://notifier@queue.example", "amqp://notifier@queue.example:5672/"),
        ("amqp://:example-secret@queue.example", "amqp://:example-secret@queue.example:5672/"),
        (
            "amqps://notifier:example%23secret@queue.example/events%2Fwest?heartbeat=15",
            "amqps://notifier:example%23secret@queue.example:5671/events%2Fwest?heartbeat=15",
        ),
    ] {
        let settings = enabled(&DEFAULT_AMQPKVS, &[(target::AMQP_URL, endpoint)]);
        let entries = HashMap::from([("unit-amqp-uri".to_string(), settings)]);

        let configured = get_notify_amqp(&entries).unwrap();

        assert_eq!(configured["unit-amqp-uri"].url, expected);
    }
}

#[tokio::test]
async fn a_non_notification_subsystem_has_no_notification_destinations() {
    let cancel = tokio_util::sync::CancellationToken::new();
    let cfg = config::Config::default();

    let targets = super::fetch_sub_sys_targets(&cancel, &cfg, config::API_SUB_SYS, None).await.unwrap();

    assert!(targets.is_empty());
}

#[cfg(all(
    feature = "amqp",
    feature = "elasticsearch",
    feature = "kafka",
    feature = "mqtt",
    feature = "mysql",
    feature = "nats",
    feature = "nsq",
    feature = "postgres",
    feature = "redis",
))]
#[tokio::test]
async fn configured_notification_kinds_are_built_under_the_same_named_target() {
    let _guard = env::lock_set_env();
    let id = "unit-notify-archive";
    let definitions: &[(&str, &str, &[(&str, &str)])] = &[
        (config::NOTIFY_AMQP_SUB_SYS, "amqp", &[(target::AMQP_URL, "amqp://rabbit.example:5672/events")]),
        (config::NOTIFY_ES_SUB_SYS, "elasticsearch", &[
            (target::ELASTIC_URL, "https://index.example:9200"),
            (target::ELASTIC_INDEX, "event_journal"),
        ]),
        (config::NOTIFY_KAFKA_SUB_SYS, "kafka", &[
            (target::KAFKA_BROKERS, "kafka.example:9092"),
            (target::KAFKA_TOPIC, "objects"),
        ]),
        (config::NOTIFY_MQTT_SUB_SYS, "mqtt", &[
            (target::MQTT_BROKER, "tcp://mqtt.example:1883"),
            (target::MQTT_TOPIC, "objects/created"),
        ]),
        (config::NOTIFY_MY_SQL_SUB_SYS, "mysql", &[
            (target::MY_SQLDSN_STRING, "archive@tcp(mysql.example:3306)/events"),
            (target::MY_SQL_TABLE, "object_log"),
        ]),
        (config::NOTIFY_NATS_SUB_SYS, "nats", &[
            (target::NATS_ADDRESS, "nats.example:4222"),
            (target::NATS_SUBJECT, "objects.created"),
        ]),
        (config::NOTIFY_NSQ_SUB_SYS, "nsq", &[
            (target::NSQ_ADDRESS, "nsq.example:4150"),
            (target::NSQ_TOPIC, "objects-created"),
        ]),
        (config::NOTIFY_POSTGRES_SUB_SYS, "postgresql", &[
            (target::POSTGRES_CONNECTION_STRING, "host=pg.example dbname=events"),
            (target::POSTGRES_TABLE, "object_log"),
        ]),
        (config::NOTIFY_REDIS_SUB_SYS, "redis", &[
            (target::REDIS_ADDRESS, "redis.example:6379"),
            (target::REDIS_KEY, "archive-objects"),
        ]),
        (config::NOTIFY_WEBHOOK_SUB_SYS, "webhook", &[(target::WEBHOOK_ENDPOINT, "https://hook.example/events")]),
    ];
    let cfg = config::Config(definitions.iter().map(|(subsystem, _, values)| {
        let defaults = &super::DEFAULT_NOTIFICATION_KVS[*subsystem];
        (subsystem.to_string(), HashMap::from([(id.to_string(), enabled(defaults, values))]))
    }).collect());

    let cancellation = tokio_util::sync::CancellationToken::new();
    let registered = super::fetch_enabled_targets(&cancellation, &cfg, None).await.unwrap();

    assert_eq!(registered.list_all().len(), definitions.len());
    for (_, kind, _) in definitions {
        let name = crate::internal::event::TargetID { id: id.into(), name: (*kind).into() };
        let destination = registered.get(&name).expect("enabled target is registered by id and kind");
        assert_eq!(destination.id(), name);
        assert!(destination.store().is_none());
        destination.close().unwrap();
    }
}

fn enabled(defaults: &KVS, fields: &[(&str, &str)]) -> KVS {
    let mut kvs = defaults.clone();
    kvs.set(config::ENABLE, config::ENABLE_ON);
    for &(key, value) in fields {
        kvs.set(key, value);
    }
    kvs
}

struct Override(String);

impl Override {
    fn set(name: String, value: &str) -> Self {
        envname::override_var(&name, Some(value));
        Self(name)
    }
}

impl Drop for Override {
    fn drop(&mut self) {
        envname::drop_override(&self.0);
    }
}

#[test]
fn kafka_settings_keep_brokers_credentials_and_the_named_topic_override() {
    let _guard = env::lock_set_env();
    let id = "kafka-unit-archive";
    let _topic = Override::set(format!("{}_{id}", target::ENV_KAFKA_TOPIC), "object-archive");
    let folder = std::env::temp_dir();
    let config = enabled(
        &DEFAULT_KAFKA_KVS,
        &[
            (target::KAFKA_BROKERS, "broker.example:9092,[2001:db8::53]:9093"),
            (target::KAFKA_TOPIC, "stored-topic"),
            (target::KAFKA_QUEUE_DIR, &folder.to_string_lossy()),
            (target::KAFKA_QUEUE_LIMIT, "32"),
            (target::KAFKA_VERSION, "3.6.1"),
            (target::KAFKA_BATCH_SIZE, "4"),
            (target::KAFKA_BATCH_COMMIT_TIMEOUT, "2s"),
            (target::KAFKA_SASL, "on"),
            (target::KAFKA_SASL_USERNAME, "archive"),
            (target::KAFKA_SASL_PASSWORD, "broker-fixture"),
            (target::KAFKA_SASL_MECHANISM, "sha512"),
            (target::KAFKA_TLS, "on"),
            (target::KAFKA_TLS_SKIP_VERIFY, "on"),
            (target::KAFKA_TLS_CLIENT_AUTH, "2"),
            (target::KAFKA_CLIENT_TLS_CERT, "client.pem"),
            (target::KAFKA_CLIENT_TLS_KEY, "client.key"),
            (target::KAFKA_COMPRESSION_CODEC, "gzip"),
            (target::KAFKA_COMPRESSION_LEVEL, "4"),
        ],
    );
    let kvs = HashMap::from([
        (id.to_string(), config),
        ("kafka-unit-disabled".to_string(), DEFAULT_KAFKA_KVS.clone()),
    ]);

    let args = get_notify_kafka(&kvs).unwrap();

    assert_eq!(args.len(), 1);
    let args = &args[id];
    assert!(args.enable);
    assert_eq!(
        args.brokers.iter().map(|host| host.string()).collect::<Vec<_>>(),
        ["broker.example:9092", "[2001:db8::53]:9093"]
    );
    assert_eq!(args.topic, "object-archive");
    assert_eq!(args.queue_dir, folder.to_string_lossy());
    assert_eq!(args.queue_limit, 32);
    assert_eq!(args.version, "3.6.1");
    assert_eq!(args.batch_size, 4);
    assert_eq!(args.batch_commit_timeout, Duration::from_secs(2));
    assert!(args.sasl.enable);
    assert_eq!(args.sasl.user, "archive");
    assert_eq!(args.sasl.password, "broker-fixture");
    assert_eq!(args.sasl.mechanism, "sha512");
    assert!(args.tls.enable);
    assert!(args.tls.skip_verify);
    assert_eq!(args.tls.client_auth, 2);
    assert_eq!(args.tls.client_tls_cert, "client.pem");
    assert_eq!(args.tls.client_tls_key, "client.key");
    assert_eq!(args.producer.compression, "gzip");
    assert_eq!(args.producer.compression_level, 4);
}

#[test]
fn kafka_settings_reject_malformed_brokers_and_invalid_queue_settings() {
    let _guard = env::lock_set_env();
    let cases = [
        (target::KAFKA_BROKERS, "", "brokers' cannot be empty"),
        (target::KAFKA_BROKERS, "broker.example,", "invalid argument"),
        (target::KAFKA_QUEUE_LIMIT, "large", "invalid digit"),
        (target::KAFKA_TLS_CLIENT_AUTH, "required", "invalid digit"),
        (
            target::KAFKA_QUEUE_DIR,
            "relative/path",
            "queueDir path should be absolute",
        ),
        (target::KAFKA_VERSION, "rolling", "invalid version"),
        (target::KAFKA_BATCH_SIZE, "many", "invalid digit"),
        (
            target::KAFKA_BATCH_SIZE,
            "3",
            "batch should be enabled only if queue dir is enabled",
        ),
        (
            target::KAFKA_BATCH_COMMIT_TIMEOUT,
            "1s",
            "batch commit timeout should be set only",
        ),
    ];
    for (key, value, expected) in cases {
        let config = enabled(
            &DEFAULT_KAFKA_KVS,
            &[(target::KAFKA_BROKERS, "broker.example:9092"), (key, value)],
        );
        let args = get_notify_kafka(&HashMap::from([("kafka-unit-invalid".into(), config)]));
        let error = args.err().expect("malformed Kafka configuration must fail");
        assert!(error.to_string().contains(expected), "{key}: {error}");
    }
}

#[test]
fn mqtt_settings_keep_delivery_preferences_and_reject_unsupported_protocols() {
    let _guard = env::lock_set_env();
    let id = "mqtt-unit-events";
    let mut config = enabled(
        &DEFAULT_MQTTKVS,
        &[
            (target::MQTT_BROKER, "tls://mqtt.example:8883"),
            (target::MQTT_TOPIC, "objects/updated"),
            (target::MQTT_QO_S, "2"),
            (target::MQTT_USERNAME, "events"),
            (target::MQTT_PASSWORD, "mqtt-fixture"),
            (target::MQTT_RECONNECT_INTERVAL, "30s"),
            (target::MQTT_KEEP_ALIVE_INTERVAL, "15s"),
            (target::MQTT_QUEUE_LIMIT, "64"),
        ],
    );

    let settings = get_notify_mqtt(&HashMap::from([(id.to_string(), config.clone())]), None).unwrap();
    let args = &settings[id];
    assert_eq!(args.broker.string(), "tls://mqtt.example:8883");
    assert_eq!(args.topic, "objects/updated");
    assert_eq!(args.user, "events");
    assert_eq!(args.password, "mqtt-fixture");
    assert_eq!(args.qo_s, 2);
    assert_eq!(args.keep_alive, Duration::from_secs(15));
    assert_eq!(args.max_reconnect_interval, Duration::from_secs(30));
    assert_eq!(args.queue_limit, 64);

    config.set(target::MQTT_BROKER, "https://mqtt.example:8883");
    let error = get_notify_mqtt(&HashMap::from([(id.to_string(), config)]), None)
        .err()
        .expect("MQTT should reject an unrelated protocol");
    assert!(error.to_string().contains("unknown protocol"));
}

#[test]
fn mqtt_config_rejects_a_keep_alive_that_would_overflow_the_broker_field() {
    let _guard = env::lock_set_env();
    let id = "mqtt-unit-keepalive";
    let mut config = enabled(
        &DEFAULT_MQTTKVS,
        &[
            (target::MQTT_BROKER, "tcp://mqtt.example:1883"),
            (target::MQTT_TOPIC, "objects"),
            (target::MQTT_KEEP_ALIVE_INTERVAL, "65535s"),
        ],
    );
    let args = get_notify_mqtt(&HashMap::from([(id.into(), config.clone())]), None).unwrap();
    assert_eq!(args[id].keep_alive, Duration::from_secs(65535));

    config.set(target::MQTT_KEEP_ALIVE_INTERVAL, "65536s");
    let error = get_notify_mqtt(&HashMap::from([(id.into(), config)]), None)
        .err()
        .expect("the MQTT keep-alive is encoded as a 16-bit number of seconds");
    assert!(error.to_string().contains("keepAliveInterval"));
}

#[test]
fn nsq_supports_plain_tcp_settings_and_reports_unavailable_tls() {
    let _guard = env::lock_set_env();
    let id = "nsq-unit-events";
    let mut config = enabled(
        &DEFAULT_NSQKVS,
        &[
            (target::NSQ_ADDRESS, "nsq.example:4150"),
            (target::NSQ_TOPIC, "objects-created"),
            (target::NSQ_QUEUE_LIMIT, "64"),
        ],
    );
    let args = get_notify_nsq(&HashMap::from([(id.into(), config.clone())])).unwrap();
    assert_eq!(args[id].nsqd_address.string(), "nsq.example:4150");
    assert_eq!(args[id].topic, "objects-created");
    assert_eq!(args[id].queue_limit, 64);
    assert!(!args[id].tls.enable);

    config.set(target::NSQTLS, "on");
    let error = get_notify_nsq(&HashMap::from([(id.into(), config.clone())]))
        .err()
        .expect("TLS must be rejected until the NSQ producer supports it");
    assert!(error.to_string().contains("TLS to nsqd is not supported"));

    config.set(target::NSQTLS, "off");
    config.set(target::NSQ_TOPIC, "");
    let error = get_notify_nsq(&HashMap::from([(id.into(), config)]))
        .err()
        .expect("a publish target requires a topic");
    assert_eq!(error.to_string(), "empty topic");
}

#[test]
fn amqp_settings_keep_exchange_and_delivery_controls() {
    let _guard = env::lock_set_env();
    let id = "amqp-unit-routing";
    let mut config = enabled(
        &DEFAULT_AMQPKVS,
        &[
            (target::AMQP_URL, "amqps://broker.example:5671/events"),
            (target::AMQP_EXCHANGE, "notifications"),
            (target::AMQP_ROUTING_KEY, "object.created"),
            (target::AMQP_EXCHANGE_TYPE, "topic"),
            (target::AMQP_DELIVERY_MODE, "2"),
            (target::AMQP_DURABLE, "on"),
            (target::AMQP_PUBLISHER_CONFIRMS, "on"),
            (target::AMQP_QUEUE_LIMIT, "64"),
        ],
    );

    let args = get_notify_amqp(&HashMap::from([(id.into(), config.clone())])).unwrap();
    let args = &args[id];
    assert!(args.url.to_string().contains("broker.example:5671/events"));
    assert_eq!(args.exchange, "notifications");
    assert_eq!(args.routing_key, "object.created");
    assert_eq!(args.exchange_type, "topic");
    assert_eq!(args.delivery_mode, 2);
    assert!(args.durable);
    assert!(args.publisher_confirms);
    assert_eq!(args.queue_limit, 64);

    config.set(target::AMQP_URL, "https://broker.example/events");
    let error = get_notify_amqp(&HashMap::from([(id.into(), config)]))
        .err()
        .expect("AMQP should reject an unrelated protocol");
    assert!(error.to_string().contains("AMQP scheme"));
}
