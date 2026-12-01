use super::{
    Config, LOG_CH_BUFFERS, LOG_CH_LOCK, MAX_WORKERS, MAX_WORKERS_WITH_BATCH_EVENTS, batch_count,
    create_or_adjust_global_buffer, entry_to_value, new,
};
use crate::pkg::net::parse_httpurl;
use serde_json::json;

fn configuration(name: &str, queue_size: isize, batch_size: isize) -> Config {
    Config {
        name: name.into(),
        endpoint: Some(parse_httpurl("https://audit.example/logs").unwrap()),
        queue_size,
        batch_size,
        ..Default::default()
    }
}

#[test]
fn webhook_batch_size_selects_a_worker_limit_and_payload_type() {
    for (batch_size, size, limit, payload_type) in [
        (0, 1, MAX_WORKERS, "application/json"),
        (100, 100, MAX_WORKERS, ""),
        (101, 101, MAX_WORKERS_WITH_BATCH_EVENTS, ""),
    ] {
        let target = new(configuration("batch-limit", 4, batch_size)).unwrap();
        assert_eq!(target.batch_size, size);
        assert_eq!(target.max_workers, limit);
        assert_eq!(target.payload_type, payload_type);
    }
    let Err(error) = new(Config::default()) else {
        panic!("a webhook requires an endpoint")
    };
    assert!(error.to_string().contains("endpoint"));
}

#[test]
fn resizing_a_handover_queue_retains_already_queued_entries_in_order() {
    let config = configuration("unit-handover-capacity", 4, 1);
    let current = new(config.clone()).unwrap();
    let replacement = new(config).unwrap();
    create_or_adjust_global_buffer(&current, &replacement);
    let base_capacity = 4 + MAX_WORKERS as usize;
    {
        let _guard = LOG_CH_LOCK.lock();
        let buffers = LOG_CH_BUFFERS.lock();
        let (sender, receiver) = &buffers[&replacement.name()];
        assert_eq!(receiver.capacity(), Some(base_capacity));
        sender.try_send(json!({"id": 1})).unwrap();
        sender.try_send(json!({"id": 2})).unwrap();
    }

    create_or_adjust_global_buffer(&current, &replacement);

    let _guard = LOG_CH_LOCK.lock();
    let (_, receiver) = LOG_CH_BUFFERS.lock().remove(&replacement.name()).unwrap();
    assert_eq!(receiver.capacity(), Some(base_capacity + 2));
    assert_eq!(
        receiver.try_iter().collect::<Vec<_>>(),
        [json!({"id": 1}), json!({"id": 2})]
    );
}

#[test]
fn webhook_entry_conversion_preserves_supported_payload_types() {
    let value = json!({"object": "saved"});
    assert_eq!(entry_to_value(&value).unwrap(), value);

    let log = crate::admin_types::logger::log::Entry {
        message: "queued".into(),
        ..Default::default()
    };
    assert_eq!(entry_to_value(&log).unwrap()["message"], "queued");
    let audit = crate::admin_types::logger::audit::Entry {
        event: "PutObject".into(),
        ..Default::default()
    };
    assert_eq!(entry_to_value(&audit).unwrap()["event"], "PutObject");

    let error = entry_to_value(&7_u16).unwrap_err();
    assert_eq!(error.to_string(), "unexpected log entry structure");
}

#[test]
fn persisted_webhook_names_distinguish_single_entries_and_batches() {
    assert_eq!(batch_count("entry-id").unwrap(), 1);
    assert_eq!(batch_count("7:batch-id").unwrap(), 7);
    assert!(batch_count("invalid:batch-id").is_err());
}
