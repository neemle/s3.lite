//! Failures that the notification code reports to the operator: the log of a failed start, the offline check of a configured
//! target and the errors of a sub-system that cannot be tested or built.
use crate::common::{clean, wait_for, FakeTarget, TempDir};
use anyhow::Result;
use parking_lot::Mutex;
use s3lite_config::internal::config as cfg;
use s3lite_ctx::Ctx;
use s3lite_logger::internal::logger::target::loggertypes::{TargetStats, TargetType, TARGET_HTTP};
use s3lite_logger::internal::logger::{LogSink, SYSTEM_TARGETS};
use s3lite_notify::internal::config::notify;
use s3lite_notify::internal::event::EventTarget;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// A log target that keeps the text of every entry it gets.
struct MemSink {
    seen: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl LogSink for MemSink {
    fn string(&self) -> String {
        "mem".to_string()
    }
    fn endpoint(&self) -> String {
        String::new()
    }
    fn stats(&self) -> TargetStats {
        TargetStats::default()
    }
    async fn initialize(&self, _ctx: &Ctx) -> Result<()> {
        Ok(())
    }
    fn is_online(&self, _ctx: &Ctx) -> bool {
        true
    }
    fn cancel(&self) {}
    fn deliver_entry(&self, _ctx: &Ctx, entry: &dyn std::any::Any) -> Result<()> {
        if let Some(entry) = entry.downcast_ref::<s3lite_admin_types::logger::log::Entry>() {
            self.seen.lock().push(serde_json::to_string(entry)?);
        }
        Ok(())
    }
    fn type_(&self) -> TargetType {
        TARGET_HTTP
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failure_of_the_notify_subsystem_reaches_the_log_targets_once() {
    let _e = clean();
    let sink = Arc::new(MemSink { seen: Mutex::new(Vec::new()) });
    SYSTEM_TARGETS.set(vec![sink.clone()]);
    let error = anyhow::anyhow!("the broker said no");
    notify::log_once_if(&Ctx::background(), Some(&error), "target-1", &[]);
    notify::log_once_if(&Ctx::background(), Some(&error), "target-1", &[]);
    notify::log_once_if(&Ctx::background(), None, "target-1", &[]);
    wait_for("the entry", || !sink.seen.lock().is_empty());
    let seen = sink.seen.lock().clone();
    SYSTEM_TARGETS.set(vec![]);
    assert!(seen[0].contains("the broker said no"), "{seen:?}");
    assert_eq!(seen.len(), 1, "the same failure of the same target is logged once: {seen:?}");
}

#[test]
fn a_target_that_is_not_active_fails_the_check_of_a_target_that_must_be_online() {
    let _e = clean();
    let sleeping = FakeTarget::new("sleeping");
    sleeping.inactive.store(true, Ordering::SeqCst);
    let broken = FakeTarget::new("broken");
    broken.fail.store(true, Ordering::SeqCst);
    let active = FakeTarget::new("active");
    let targets: Vec<Arc<dyn EventTarget>> = vec![active.clone(), sleeping.clone(), broken.clone()];

    notify::check_targets_state(&targets, &HashMap::new()).unwrap();
    assert_eq!(sleeping.closes.load(Ordering::SeqCst), 1, "the targets are closed after the check");

    let mut must_be_online = HashMap::new();
    must_be_online.insert("sleeping".to_string(), true);
    let error = notify::check_targets_state(&targets, &must_be_online).unwrap_err().to_string();
    assert!(error.starts_with("error (sleeping:fake): one or more targets are offline"), "{error}");

    must_be_online.clear();
    must_be_online.insert("active".to_string(), true);
    notify::check_targets_state(&targets, &must_be_online).unwrap();
    must_be_online.insert("broken".to_string(), true);
    assert!(notify::check_targets_state(&targets, &must_be_online).unwrap_err().to_string().starts_with("error (broken:fake)"));
}

fn webhook_config(pairs: &[(&str, &str)]) -> cfg::Config {
    let mut kvs = notify::DEFAULT_NOTIFICATION_KVS[cfg::NOTIFY_WEBHOOK_SUB_SYS].clone();
    kvs.set(cfg::ENABLE, cfg::ENABLE_ON);
    for (key, value) in pairs {
        kvs.set(key, value);
    }
    let mut config = cfg::Config::default();
    config.entry(cfg::NOTIFY_WEBHOOK_SUB_SYS.to_string()).or_default().insert(cfg::DEFAULT.to_string(), kvs);
    config
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sub_system_that_cannot_be_checked_or_built_is_an_error_of_the_test() {
    let _e = clean();
    let cancel = CancellationToken::new();
    let unknown_key = webhook_config(&[("no_such_key", "x")]);
    let error = notify::test_sub_sys_notification_targets(&cancel, None, &unknown_key, cfg::NOTIFY_WEBHOOK_SUB_SYS, None).await.unwrap_err().to_string();
    assert!(!error.is_empty());
    let bad_number = webhook_config(&[("endpoint", "http://127.0.0.1:1/hook"), ("queue_limit", "many")]);
    assert!(notify::test_sub_sys_notification_targets(&cancel, None, &bad_number, cfg::NOTIFY_WEBHOOK_SUB_SYS, None).await.is_err());
    let blocked = TempDir::new("blocked-queue");
    let file = blocked.0.join("file");
    std::fs::write(&file, b"x").unwrap();
    let queue_dir = file.join("queue").to_string_lossy().to_string();
    let unusable_queue = webhook_config(&[("endpoint", "http://127.0.0.1:1/hook"), ("queue_dir", &queue_dir)]);
    let error = notify::fetch_sub_sys_targets(&cancel, &unusable_queue, cfg::NOTIFY_WEBHOOK_SUB_SYS, None).await.err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of Webhook"), "{error}");
}

fn sub_system_config(subsys: &str, pairs: &[(&str, &str)]) -> cfg::Config {
    let mut kvs = notify::DEFAULT_NOTIFICATION_KVS[subsys].clone();
    kvs.set(cfg::ENABLE, cfg::ENABLE_ON);
    for (key, value) in pairs {
        kvs.set(key, value);
    }
    let mut config = cfg::Config::default();
    config.entry(subsys.to_string()).or_default().insert(cfg::DEFAULT.to_string(), kvs);
    config
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_keys_and_the_values_of_a_sub_system_are_checked_when_its_targets_are_fetched() {
    let _e = clean();
    let cancel = CancellationToken::new();
    let unknown_key = sub_system_config(cfg::NOTIFY_WEBHOOK_SUB_SYS, &[("no_such_key", "x")]);
    assert!(notify::fetch_sub_sys_targets(&cancel, &unknown_key, cfg::NOTIFY_WEBHOOK_SUB_SYS, None).await.is_err());
    let foreign_protocol = sub_system_config(cfg::NOTIFY_MQTT_SUB_SYS, &[("broker", "http://broker.test:1883"), ("topic", "events")]);
    let error = notify::fetch_sub_sys_targets(&cancel, &foreign_protocol, cfg::NOTIFY_MQTT_SUB_SYS, None).await.err().expect("http is no MQTT protocol").to_string();
    assert_eq!(error, "unknown protocol in broker address");
    // a target without an `enable` setting is not checked for unknown keys, and a disabled one has no targets
    let mut without_enable = sub_system_config(cfg::NOTIFY_WEBHOOK_SUB_SYS, &[("no_such_key", "x")]);
    let kvs = without_enable.get_mut(cfg::NOTIFY_WEBHOOK_SUB_SYS).unwrap().get_mut(cfg::DEFAULT).unwrap();
    kvs.0.retain(|kv| kv.key != cfg::ENABLE);
    assert!(notify::fetch_sub_sys_targets(&cancel, &without_enable, cfg::NOTIFY_WEBHOOK_SUB_SYS, None).await.is_err(), "its other settings are still parsed");
    let named_credentials = sub_system_config(cfg::NOTIFY_NATS_SUB_SYS, &[("address", "127.0.0.1:4222"), ("subject", "events"), ("user_credentials", "/etc/nats/user.creds")]);
    let targets = notify::fetch_sub_sys_targets(&cancel, &named_credentials, cfg::NOTIFY_NATS_SUB_SYS, None).await.unwrap();
    assert_eq!(targets.len(), 1);
}

#[test]
fn an_amqp_url_is_completed_like_the_reference_client_does() {
    let _e = clean();
    let url_of = |url: &str| {
        let mut kvs = notify::DEFAULT_NOTIFICATION_KVS[cfg::NOTIFY_AMQP_SUB_SYS].clone();
        kvs.set(cfg::ENABLE, cfg::ENABLE_ON);
        kvs.set("url", url);
        let mut map = HashMap::new();
        map.insert("1".to_string(), kvs);
        notify::get_notify_amqp(&map).map(|mut targets| targets.remove("1").unwrap().url)
    };
    assert_eq!(url_of("amqp://guest:pw@broker/vh").unwrap(), "amqp://guest:pw@broker:5672/vh");
    assert_eq!(url_of("amqps://broker:1234").unwrap(), "amqps://broker:1234/");
    assert_eq!(url_of("amqp://guest@broker").unwrap(), "amqp://guest@broker:5672/");
    assert_eq!(url_of("amqp:///vh").unwrap(), "amqp://localhost:5672/vh");
    assert_eq!(url_of("amqp://:pw@broker/").unwrap(), "amqp://:pw@broker:5672/");
    assert_eq!(url_of("amqp://broker/vh?heartbeat=5").unwrap(), "amqp://broker:5672/vh?heartbeat=5");
    assert!(url_of("http://broker").unwrap_err().to_string().contains("scheme"));
    assert!(url_of("not a uri").is_err());
}
