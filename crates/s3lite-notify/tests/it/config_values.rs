//! Values of the notification configuration that are written in more than one way, or are out of range.
use crate::common::clean;
use s3lite_config::internal::config::{self, KVS};
use s3lite_notify::internal::config::notify;
use std::collections::HashMap;
use tokio_util::sync::CancellationToken;

async fn built(subsys: &str, pairs: &[(&str, &str)]) -> anyhow::Result<usize> {
    let mut kvs: KVS = notify::DEFAULT_NOTIFICATION_KVS[subsys].clone();
    kvs.set("enable", "on");
    for (key, value) in pairs {
        kvs.set(key, value);
    }
    let mut settings = config::Config::default();
    settings.insert(subsys.to_string(), HashMap::from([("1".to_string(), kvs)]));
    notify::fetch_sub_sys_targets(&CancellationToken::new(), &settings, subsys, None).await.map(|targets| targets.len())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_nats_ping_interval_is_nanoseconds_or_a_duration() {
    let _e = clean();
    for interval in ["5000000000", "5s"] {
        let outcome = built(config::NOTIFY_NATS_SUB_SYS, &[("address", "127.0.0.1:1"), ("subject", "s"), ("ping_interval", interval)]).await;
        if let Err(error) = outcome {
            assert!(!error.to_string().contains("duration"), "{interval}: {error}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_negative_queue_limit_is_refused() {
    let _e = clean();
    let pairs = [("connection_string", "host=db.test dbname=events"), ("table", "events"), ("queue_limit", "-1")];
    let error = built(config::NOTIFY_POSTGRES_SUB_SYS, &pairs).await.unwrap_err();
    assert!(error.to_string().contains("queue limit cannot be negative"), "{error}");
}
