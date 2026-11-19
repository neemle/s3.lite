//! Panic paths: a sink that panics must not poison the registry or stop the other sinks from being managed.
use crate::common::{clean, ctx, server, MemSink};
use s3lite_kernel::domain::kernel::net as xnet;
use s3lite_logsink::internal::logger::target::http;
use s3lite_logsink::internal::logger::target::loggertypes::TARGET_KAFKA;
use s3lite_logsink::internal::logger::{self as logger, LogSink};
use s3lite_testkit::catch_panic;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panicking_sink_does_not_poison_the_registry_for_the_next_update() {
    let _e = clean();
    let bad = MemSink::new("bad", TARGET_KAFKA);
    bad.panic_on_send.store(true, Ordering::SeqCst);
    logger::SYSTEM_TARGETS.set(vec![bad.clone() as Arc<dyn LogSink>]);
    let caught = catch_panic(|| logger::log_if(&ctx(), "s", anyhow::anyhow!("boom"), &[]));
    assert_eq!(caught.unwrap_err(), "sink bad exploded");
    // the registry is still readable and an update can replace the broken sink
    assert_eq!(logger::system_targets().len(), 1);
    let srv = server(200);
    let cfg = http::Config {
        enabled: true,
        name: "fresh".into(),
        endpoint: Some(xnet::parse_httpurl(&srv.url).unwrap()),
        batch_size: 1,
        queue_size: 5,
        http_timeout: Duration::from_secs(5),
        ..Default::default()
    };
    // the panicking sink is of another type than http, so it is retained next to the new one
    let errs = logger::update_http_webhooks(&ctx(), &HashMap::from([("fresh".to_string(), cfg)])).await;
    let all = logger::system_targets();
    let count = all.len();
    // stop the worker before asserting: a failed assertion must not leave a blocking task behind
    tokio::task::spawn_blocking(move || all.iter().filter(|blocking| blocking.string() == "fresh").for_each(|blocking| blocking.cancel())).await.unwrap();
    assert!(errs.is_empty());
    assert_eq!(count, 2);
}

#[test]
fn a_panic_while_cancelling_one_sink_does_not_stop_the_others() {
    let _e = clean();
    let bad = MemSink::http("bad");
    bad.panic_on_cancel.store(true, Ordering::SeqCst);
    let good = MemSink::http("good");
    // each cancel runs on its own thread: the panic of one never reaches the caller or the other sink
    logger::cancel_targets(&vec![bad.clone() as Arc<dyn LogSink>, good.clone() as Arc<dyn LogSink>]);
    let deadline = Instant::now() + Duration::from_secs(5);
    while good.cancels.load(Ordering::SeqCst) == 0 || bad.cancels.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "sinks were not cancelled in time");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!((bad.cancels.load(Ordering::SeqCst), good.cancels.load(Ordering::SeqCst)), (1, 1));
}
