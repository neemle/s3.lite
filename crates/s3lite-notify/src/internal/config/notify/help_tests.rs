use super::*;
use crate::internal::config::notify::DEFAULT_NOTIFICATION_KVS;

#[test]
fn each_notification_target_documents_the_queue_settings_it_accepts() {
    let targets = [
        (config::NOTIFY_WEBHOOK_SUB_SYS, &*HELP_WEBHOOK, target::WEBHOOK_QUEUE_DIR, target::WEBHOOK_QUEUE_LIMIT),
        (config::NOTIFY_AMQP_SUB_SYS, &*HELP_AMQP, target::AMQP_QUEUE_DIR, target::AMQP_QUEUE_LIMIT),
        (config::NOTIFY_KAFKA_SUB_SYS, &*HELP_KAFKA, target::KAFKA_QUEUE_DIR, target::KAFKA_QUEUE_LIMIT),
        (config::NOTIFY_MQTT_SUB_SYS, &*HELP_MQTT, target::MQTT_QUEUE_DIR, target::MQTT_QUEUE_LIMIT),
        (config::NOTIFY_POSTGRES_SUB_SYS, &*HELP_POSTGRES, target::POSTGRES_QUEUE_DIR, target::POSTGRES_QUEUE_LIMIT),
        (config::NOTIFY_MY_SQL_SUB_SYS, &*HELP_MY_SQL, target::MY_SQL_QUEUE_DIR, target::MY_SQL_QUEUE_LIMIT),
        (config::NOTIFY_NATS_SUB_SYS, &*HELP_NATS, target::NATS_QUEUE_DIR, target::NATS_QUEUE_LIMIT),
        (config::NOTIFY_NSQ_SUB_SYS, &*HELP_NSQ, target::NSQ_QUEUE_DIR, target::NSQ_QUEUE_LIMIT),
        (config::NOTIFY_ES_SUB_SYS, &*HELP_ES, target::ELASTIC_QUEUE_DIR, target::ELASTIC_QUEUE_LIMIT),
        (config::NOTIFY_REDIS_SUB_SYS, &*HELP_REDIS, target::REDIS_QUEUE_DIR, target::REDIS_QUEUE_LIMIT),
    ];

    for (subsystem, help, directory_key, limit_key) in targets {
        let defaults = &DEFAULT_NOTIFICATION_KVS[subsystem];
        for (key, expected_type) in [(directory_key, "path"), (limit_key, "number")] {
            let (entry, documented) = help.lookup(key);
            assert!(documented && defaults.lookup(key).1, "{subsystem} {key}");
            assert_eq!(entry.type_, expected_type);
            assert!(entry.optional && !entry.secret);
        }
    }
}

#[test]
fn notification_help_marks_tokens_and_passwords_as_secrets() {
    let secrets = [
        (&*HELP_WEBHOOK, target::WEBHOOK_AUTH_TOKEN),
        (&*HELP_KAFKA, target::KAFKA_SASL_PASSWORD),
        (&*HELP_MQTT, target::MQTT_PASSWORD),
        (&*HELP_NATS, target::NATS_PASSWORD),
        (&*HELP_NATS, target::NATS_TOKEN),
        (&*HELP_ES, target::ELASTIC_PASSWORD),
        (&*HELP_REDIS, target::REDIS_PASSWORD),
    ];
    for (help, key) in secrets {
        let (entry, found) = help.lookup(key);
        assert!(found && entry.sensitive && entry.secret, "{key}");
    }

    let (endpoint, found) = HELP_WEBHOOK.lookup(target::WEBHOOK_ENDPOINT);
    assert!(found && endpoint.sensitive && !endpoint.secret);
}

#[test]
fn nats_help_documents_the_skip_verify_default_the_target_actually_uses() {
    let (entry, found) = HELP_NATS.lookup(target::NATSTLS_SKIP_VERIFY);
    assert!(found, "tls_skip_verify must be documented");
    assert_eq!(entry.type_, "on|off");
    assert!(!target::NATSArgs::default().tls_skip_verify, "the NATS target verifies the server certificate by default");
    assert!(entry.description.contains("defaults to 'off'"), "the help promises a different default: {}", entry.description);
}
