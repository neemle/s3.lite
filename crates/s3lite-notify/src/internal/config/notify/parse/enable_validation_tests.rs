use super::{DEFAULT_KAFKA_KVS, fetch_sub_sys_targets};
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
