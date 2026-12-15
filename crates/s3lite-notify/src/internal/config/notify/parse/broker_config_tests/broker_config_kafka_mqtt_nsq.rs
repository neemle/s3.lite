use super::*;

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
