//! Swapping the configured sinks in the logger registry (`UpdateHTTPWebhooks`, `UpdateAuditWebhooks`,
//! `UpdateAuditKafkaTargets`).
use crate::common::{clean, ctx, server, wait_for, MemSink, Server};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger::target::loggertypes::{TargetHTTP, TargetKafka};
use s3lite_logsink::internal::logger::{self as logger, LogSink};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

fn cfg(srv: &Server, name: &str) -> http::Config {
    http::Config {
        Enabled: true,
        Name: name.to_string(),
        Endpoint: Some(xnet::ParseHTTPURL(&srv.url).unwrap()),
        BatchSize: 1,
        QueueSize: 10,
        MaxRetry: 1,
        RetryIntvl: Duration::from_millis(50),
        HTTPTimeout: Duration::from_secs(5),
        ..Default::default()
    }
}

fn names(t: &[Arc<dyn LogSink>]) -> Vec<String> {
    let mut v: Vec<String> = t.iter().map(|t| t.String()).collect();
    v.sort();
    v
}

async fn stop_all(ts: Vec<Arc<dyn LogSink>>) {
    tokio::task::spawn_blocking(move || ts.iter().for_each(|t| t.Cancel())).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn enabled_webhooks_are_registered_initialized_and_other_sinks_are_kept() {
    let _e = clean();
    let srv = server(200);
    let kept = MemSink::new("kafka-ish", TargetKafka);
    logger::systemTargets.set(vec![kept.clone() as Arc<dyn LogSink>]);
    let cfgs = HashMap::from([("a".to_string(), cfg(&srv, "a")), ("off".to_string(), http::Config { Enabled: false, ..cfg(&srv, "off") })]);
    let errs = logger::UpdateHTTPWebhooks(&ctx(), &cfgs).await;
    assert!(errs.is_empty(), "{errs:?}");
    let now = logger::SystemTargets();
    assert_eq!(names(&now), vec!["a", "kafka-ish"], "the disabled one is not created, the foreign one stays");
    let hook = now.iter().find(|t| t.Type() == TargetHTTP).unwrap().clone();
    hook.Send(&ctx(), &s3lite_admin_types::logger::log::Entry { Message: "m".into(), ..Default::default() }).unwrap();
    wait_for("delivery", || !srv.reqs.lock().is_empty());
    assert!(logger::AuditTargets().is_empty());
    stop_all(now).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn audit_webhooks_go_to_the_audit_registry() {
    let _e = clean();
    let srv = server(200);
    let errs = logger::UpdateAuditWebhooks(&ctx(), &HashMap::from([("x".to_string(), cfg(&srv, "x"))])).await;
    assert!(errs.is_empty());
    assert!(logger::SystemTargets().is_empty());
    let audit = logger::AuditTargets();
    assert_eq!(names(&audit), vec!["x"]);
    stop_all(audit).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn re_configuring_a_webhook_cancels_the_old_target_and_forwards_to_the_new_one() {
    let _e = clean();
    let srv = server(200);
    let one = HashMap::from([("a".to_string(), cfg(&srv, "a"))]);
    assert!(logger::UpdateHTTPWebhooks(&ctx(), &one).await.is_empty());
    let old = logger::SystemTargets()[0].clone();
    assert!(logger::UpdateHTTPWebhooks(&ctx(), &one).await.is_empty());
    let new = logger::SystemTargets()[0].clone();
    assert!(!Arc::ptr_eq(&old, &new), "a new target replaced the old one");
    // the old target is cancelled in the background and then hands entries on to the replacement
    wait_for("the old target to be closed", || {
        let before = new.Stats().TotalMessages;
        let _ = old.Send(&ctx(), &s3lite_admin_types::logger::log::Entry::default());
        new.Stats().TotalMessages > before
    });
    stop_all(vec![new]).await;
}

#[tokio::test]
async fn an_audit_kafka_target_whose_init_fails_is_still_registered_and_webhooks_are_retained() {
    let _e = clean();
    let srv = server(200);
    let keep = http::New(cfg(&srv, "keep")).unwrap();
    logger::auditTargets.set(vec![keep.clone() as Arc<dyn LogSink>]);
    let mut kcfg = logger::NewConfig();
    kcfg.AuditKafka.insert("k".to_string(), s3lite_logsink::internal::logger::target::kafka::Config { Enabled: true, QueueSize: 1, ..Default::default() });
    kcfg.AuditKafka.insert("off".to_string(), s3lite_logsink::internal::logger::target::kafka::Config::default());
    let errs = logger::UpdateAuditKafkaTargets(&ctx(), &kcfg).await;
    assert_eq!(errs.len(), 1);
    assert!(errs[0].to_string().contains("no broker address found"), "{}", errs[0]);
    let audit = logger::AuditTargets();
    assert_eq!(names(&audit), vec!["kafka", "keep"]);
    assert_eq!(audit.iter().filter(|t| t.Type() == TargetKafka).count(), 1);
    // a second update replaces the kafka target and keeps the webhook
    let errs = logger::UpdateAuditKafkaTargets(&ctx(), &logger::NewConfig()).await;
    assert!(errs.is_empty());
    assert_eq!(names(&logger::AuditTargets()), vec!["keep"]);
}
