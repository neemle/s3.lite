//! Swapping the configured sinks in the logger registry (`UpdateHTTPWebhooks`, `UpdateAuditWebhooks`,
//! `UpdateAuditKafkaTargets`).
use crate::common::{clean, ctx, server, wait_for, MemSink, Server};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger::target::loggertypes::{TARGET_HTTP, TARGET_KAFKA};
use s3lite_logsink::internal::logger::{self as logger, LogSink};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

fn cfg(srv: &Server, name: &str) -> http::Config {
    http::Config {
        enabled: true,
        name: name.to_string(),
        endpoint: Some(xnet::parse_httpurl(&srv.url).unwrap()),
        batch_size: 1,
        queue_size: 10,
        max_retry: 1,
        retry_intvl: Duration::from_millis(50),
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    }
}

fn names(sinks: &[Arc<dyn LogSink>]) -> Vec<String> {
    let mut texts: Vec<String> = sinks.iter().map(|sinks| sinks.string()).collect();
    texts.sort();
    texts
}

async fn stop_all(ts: Vec<Arc<dyn LogSink>>) {
    tokio::task::spawn_blocking(move || ts.iter().for_each(|blocking| blocking.cancel())).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn enabled_webhooks_are_registered_initialized_and_other_sinks_are_kept() {
    let _e = clean();
    let srv = server(200);
    let kept = MemSink::new("kafka-ish", TARGET_KAFKA);
    logger::SYSTEM_TARGETS.set(vec![kept.clone() as Arc<dyn LogSink>]);
    let cfgs = HashMap::from([("a".to_string(), cfg(&srv, "a")), ("off".to_string(), http::Config { enabled: false, ..cfg(&srv, "off") })]);
    let errs = logger::update_http_webhooks(&ctx(), &cfgs).await;
    assert!(errs.is_empty(), "{errs:?}");
    let now = logger::system_targets();
    assert_eq!(names(&now), vec!["a", "kafka-ish"], "the disabled one is not created, the foreign one stays");
    let hook = now.iter().find(|sink| sink.type_() == TARGET_HTTP).unwrap().clone();
    hook.deliver_entry(&ctx(), &s3lite_admin_types::logger::log::Entry { message: "m".into(), ..Default::default() }).unwrap();
    wait_for("delivery", || !srv.reqs.lock().is_empty());
    assert!(logger::audit_targets().is_empty());
    stop_all(now).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn audit_webhooks_go_to_the_audit_registry() {
    let _e = clean();
    let srv = server(200);
    let errs = logger::update_audit_webhooks(&ctx(), &HashMap::from([("x".to_string(), cfg(&srv, "x"))])).await;
    assert!(errs.is_empty());
    assert!(logger::system_targets().is_empty());
    let audit = logger::audit_targets();
    assert_eq!(names(&audit), vec!["x"]);
    stop_all(audit).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn re_configuring_a_webhook_cancels_the_old_target_and_forwards_to_the_new_one() {
    let _e = clean();
    let srv = server(200);
    let one = HashMap::from([("a".to_string(), cfg(&srv, "a"))]);
    assert!(logger::update_http_webhooks(&ctx(), &one).await.is_empty());
    let old = logger::system_targets()[0].clone();
    assert!(logger::update_http_webhooks(&ctx(), &one).await.is_empty());
    let new = logger::system_targets()[0].clone();
    assert!(!Arc::ptr_eq(&old, &new), "a new target replaced the old one");
    // The old target is cancelled in the background and then hands entries on to the replacement. The worker of the
    // replacement counts an entry when it takes it from the queue, at no set time after the delivery: what the
    // replacement holds or has taken is compared with what it had before the first delivery.
    let seen = || {
        let stats = new.stats();
        stats.total_messages + stats.queue_length as i64
    };
    let before = seen();
    wait_for("the old target to be closed", || {
        let _ = old.deliver_entry(&ctx(), &s3lite_admin_types::logger::log::Entry::default());
        seen() > before
    });
    stop_all(vec![new]).await;
}

#[tokio::test]
async fn an_audit_kafka_target_whose_init_fails_is_still_registered_and_webhooks_are_retained() {
    let _e = clean();
    let srv = server(200);
    let keep = http::new(cfg(&srv, "keep")).unwrap();
    logger::AUDIT_TARGETS.set(vec![keep.clone() as Arc<dyn LogSink>]);
    let mut kcfg = logger::new_config();
    kcfg.audit_kafka.insert("k".to_string(), s3lite_logsink::internal::logger::target::kafka::Config { enabled: true, queue_size: 1, ..Default::default() });
    kcfg.audit_kafka.insert("off".to_string(), s3lite_logsink::internal::logger::target::kafka::Config::default());
    let errs = logger::update_audit_kafka_targets(&ctx(), &kcfg).await;
    assert_eq!(errs.len(), 1);
    assert!(errs[0].to_string().contains("no broker address found"), "{}", errs[0]);
    let audit = logger::audit_targets();
    assert_eq!(names(&audit), vec!["kafka", "keep"]);
    assert_eq!(audit.iter().filter(|sink| sink.type_() == TARGET_KAFKA).count(), 1);
    // a second update replaces the kafka target and keeps the webhook
    let errs = logger::update_audit_kafka_targets(&ctx(), &logger::new_config()).await;
    assert!(errs.is_empty());
    assert_eq!(names(&logger::audit_targets()), vec!["keep"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_webhook_that_cannot_start_or_be_built_is_reported_and_the_others_still_replace_the_old_ones() {
    let _e = clean();
    let srv = server(200);
    // an old http target that the new configuration does not name, and a sink that only claims to be one
    let old = http::new(cfg(&srv, "old")).unwrap();
    let impostor = MemSink::http("impostor");
    logger::SYSTEM_TARGETS.set(vec![old.clone() as Arc<dyn LogSink>, impostor]);
    let file = std::env::temp_dir().join(format!("s3lite-logsink-update-{}", std::process::id()));
    std::fs::write(&file, b"x").unwrap();
    let mut unusable_queue = cfg(&srv, "queue");
    unusable_queue.queue_dir = file.to_string_lossy().to_string();
    let mut no_endpoint = cfg(&srv, "no-endpoint");
    no_endpoint.endpoint = None;
    let configs = HashMap::from([("fine".to_string(), cfg(&srv, "fine")), ("queue".to_string(), unusable_queue), ("no-endpoint".to_string(), no_endpoint)]);
    let errors = logger::update_http_webhooks(&ctx(), &configs).await;
    let mut texts: Vec<String> = errors.iter().map(ToString::to_string).collect();
    texts.sort();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("endpoint of a webhook target is not set") && texts[1].contains("unable to initialize the queue store"), "{texts:?}");
    let registered = names(&logger::system_targets());
    assert!(registered.contains(&"fine".to_string()) && registered.contains(&"queue".to_string()) && !registered.contains(&"old".to_string()), "{registered:?}");
    stop_all(logger::system_targets()).await;
    let _ = std::fs::remove_file(&file);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_audit_kafka_target_that_connects_is_registered_without_errors() {
    use s3lite_testkit::kafka_broker::{BrokerSettings, FakeKafka};
    let _e = clean();
    let broker = FakeKafka::start(BrokerSettings { topics: vec![("audit".to_string(), 1)], ..Default::default() }).await;
    let mut kcfg = logger::new_config();
    kcfg.audit_kafka.insert("k".to_string(), s3lite_logsink::internal::logger::target::kafka::Config { enabled: true, brokers: vec![xnet::parse_host(broker.address()).unwrap()], topic: "audit".into(), queue_size: 4, ..Default::default() });
    assert!(logger::update_audit_kafka_targets(&ctx(), &kcfg).await.is_empty());
    assert_eq!(names(&logger::audit_targets()), vec!["kafka"]);
    stop_all(logger::audit_targets()).await;
}

// TEMPORARY reproduction (DOS-366): the worker of the replacement is held inside a send, so it takes nothing from its
// queue while the wait runs.
async fn held_replacement(probe: fn(&Arc<dyn LogSink>, &Arc<dyn LogSink>)) {
    let _e = clean();
    let srv = server(200);
    let held = crate::common::server_delayed(200, Duration::from_secs(3600));
    let one = HashMap::from([("a".to_string(), cfg(&srv, "a"))]);
    // a queue that stays far from full: a full one counts the refused delivery at once, inside the probe
    let two = HashMap::from([("a".to_string(), http::Config { http_timeout: Duration::from_secs(20), queue_size: 100_000, ..cfg(&held, "a") })]);
    assert!(logger::update_http_webhooks(&ctx(), &one).await.is_empty());
    let old = logger::system_targets()[0].clone();
    assert!(logger::update_http_webhooks(&ctx(), &two).await.is_empty());
    let new = logger::system_targets()[0].clone();
    new.deliver_entry(&ctx(), &s3lite_admin_types::logger::log::Entry::default()).unwrap();
    wait_for("the replacement to be busy sending", || !held.reqs.lock().is_empty());
    probe(&old, &new);
    stop_all(vec![new]).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repro_counter_around_one_delivery() {
    held_replacement(|old, new| {
        wait_for("the old target to be closed", || {
            let before = new.stats().total_messages;
            let _ = old.deliver_entry(&ctx(), &s3lite_admin_types::logger::log::Entry::default());
            new.stats().total_messages > before
        });
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repro_against_the_first_value() {
    held_replacement(|old, new| {
        let seen = || {
            let stats = new.stats();
            stats.total_messages + stats.queue_length as i64
        };
        let before = seen();
        wait_for("the old target to be closed", || {
            let _ = old.deliver_entry(&ctx(), &s3lite_admin_types::logger::log::Entry::default());
            seen() > before
        });
    })
    .await;
}

// The wait as it was, on the unheld worker, printing how many probes it needed and what the replacement had taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repro_probes_needed() {
    let _e = clean();
    let srv = server(200);
    let one = HashMap::from([("a".to_string(), cfg(&srv, "a"))]);
    assert!(logger::update_http_webhooks(&ctx(), &one).await.is_empty());
    let old = logger::system_targets()[0].clone();
    assert!(logger::update_http_webhooks(&ctx(), &one).await.is_empty());
    let new = logger::system_targets()[0].clone();
    let probes = std::sync::atomic::AtomicUsize::new(0);
    wait_for("the old target to be closed", || {
        probes.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let before = new.stats().total_messages;
        let _ = old.deliver_entry(&ctx(), &s3lite_admin_types::logger::log::Entry::default());
        let passed = new.stats().total_messages > before;
        if probes.load(std::sync::atomic::Ordering::SeqCst) % 50 == 1 || passed {
            eprintln!("probe {} passed {passed} taken {} failed {}", probes.load(std::sync::atomic::Ordering::SeqCst), new.stats().total_messages, new.stats().failed_messages);
        }
        passed
    });
    stop_all(vec![new]).await;
}
