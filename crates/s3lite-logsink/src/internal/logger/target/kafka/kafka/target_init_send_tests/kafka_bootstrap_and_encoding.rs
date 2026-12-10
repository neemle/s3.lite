use super::*;

#[tokio::test]
async fn disabled_and_malformed_kafka_settings_stop_before_bootstrap() {
    let ctx = Ctx::background();
    let producer = Arc::new(RecordingProducer::default());
    let connections = Arc::new(Mutex::new(Vec::new()));
    let disabled = capturing_target(
        Config {
            enabled: false,
            ..audit_config()
        },
        producer.clone(),
        connections.clone(),
    );
    disabled.initialize(&ctx).await.unwrap();
    assert!(!disabled.is_online(ctx.to_token()));

    let bad_version = capturing_target(
        Config {
            version: "latest".into(),
            ..audit_config()
        },
        producer,
        connections.clone(),
    );
    let error = bad_version.initialize(&ctx).await.unwrap_err();
    assert!(matches!(error.downcast_ref(), Some(KafkaError::Config(message)) if message.contains("invalid version")));

    let no_broker = new(Config {
        enabled: true,
        ..Default::default()
    });
    let error = no_broker.initialize(&ctx).await.unwrap_err();
    assert_eq!(error.to_string(), "no broker address found");
    assert!(connections.lock().is_empty());
}

#[tokio::test]
async fn failed_kafka_bootstrap_leaves_a_bounded_queue_and_reports_dropped_entries() {
    let target = new_with_connector(
        audit_config(),
        Box::new(|_| Err(KafkaError::Tls("unable to read the client certificate".into()).into())),
    );
    let ctx = Ctx::background();
    let error = target.initialize(&ctx).await.unwrap_err();
    assert!(
        matches!(error.downcast_ref(), Some(KafkaError::Tls(message)) if message == "unable to read the client certificate")
    );

    let sink: &dyn LogTarget = target.as_ref();
    assert!(sink.deliver_entry(&ctx, &"unsupported audit entry").is_err());
    sink.deliver_entry(&ctx, &json!({"message": "queued"})).unwrap();
    assert_eq!(sink.stats().queue_length, 1);
    let error = sink.deliver_entry(&ctx, &json!({"message": "overflow"})).unwrap_err();
    assert_eq!(error.to_string(), "log buffer full");
    assert_eq!(sink.stats().total_messages, 1);
    assert_eq!(sink.stats().failed_messages, 1);

    let cancelled = ctx.child();
    cancelled.cancel();
    sink.deliver_entry(&cancelled, &json!({"message": "request cancelled"}))
        .unwrap();
    assert_eq!(sink.stats().total_messages, 1);
    assert_eq!(sink.stats().failed_messages, 1);
    sink.cancel();
    target.start_kafka_logger();
    sink.deliver_entry(&ctx, &json!({"message": "retired target"})).unwrap();
    assert_eq!(sink.stats().queue_length, 0);
}

#[test]
fn kafka_counts_failed_entries_when_no_error_callback_is_configured() {
    let producer = Arc::new(RecordingProducer::default());
    let target = capturing_target(audit_config(), producer.clone(), Arc::default());
    producer.unavailable_topic.store(true, Ordering::SeqCst);

    target.log_entry(json!({"event": "GetObject"}));

    assert_eq!(target.stats().total_messages, 1);
    assert_eq!(target.stats().failed_messages, 1);
    assert!(producer.messages.lock().is_empty());
}

#[test]
fn kafka_encodes_logger_and_audit_entries_and_rejects_other_input_types() {
    let audit_entry = audit::Entry {
        event: "GetObject".into(),
        request_id: "request-0123".into(),
        ..Default::default()
    };
    let log_entry = log::Entry {
        message: "user logged in".into(),
        ..Default::default()
    };
    let log_value = entry_to_value(&log_entry).unwrap();
    let audit_value = entry_to_value(&audit_entry).unwrap();

    assert_eq!(log_value["message"], "user logged in");
    assert_eq!(audit_value["event"], "GetObject");
    assert_eq!(audit_value["requestID"], "request-0123");
    assert_eq!(entry_to_value(&log_value).unwrap(), log_value);
    assert_eq!(
        entry_to_value(&"unstructured").unwrap_err().to_string(),
        "unexpected log entry structure"
    );
}
