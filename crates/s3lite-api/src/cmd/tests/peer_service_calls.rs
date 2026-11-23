//! The service calls of a peer and the streams it opens on this node when the node is under strain or the state behind a call is
//! broken: a signal that names a time long past, a configuration that cannot be read, the limit of subscribers, a peer that
//! leaves a console log stream.
use super::peer_calls::{message, parameters, peer_of};
use super::server::TestServer;
use crate::admin_types;
use crate::cmd::peer_rest_server::{reload_tier_config, stream_console_log};
use crate::cmd::rest_kit::trace::named;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::cmd::console;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_rpc_proto::cmd::{PEER_REST_EXEC_AT, PEER_REST_LOG_MASK, PEER_REST_SIGNAL, PEER_REST_START_REBALANCE};
use s3lite_services::cmd::{
    DataUsageCacheIO, LifecycleSysHandle, NotificationRules, ObjectIO, TierConfigReloading, done,
    reload, tiers,
};
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::grid;
use s3lite_ctx::Ctx;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

async fn until(mut done: impl FnMut() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the condition did not come true in five seconds");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signal_for_a_time_that_has_passed_is_executed_at_once() {
    let server = TestServer::start("peer-signal-past").await;
    let peer = peer_of(server.app);
    let freeze = (ServiceFreeze as i64).to_string();
    let started = std::time::Instant::now();
    let mut past = parameters(&[(PEER_REST_SIGNAL, freeze.as_str()), (PEER_REST_EXEC_AT, "2001-01-01T00:00:00Z")]);
    assert!(peer.signal_service_handler(&mut past).await.1.is_none());
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(server.app.life.service_freeze_cnt.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dynamic_config_reload_reports_a_config_that_cannot_be_read() {
    let server = TestServer::start("peer-reload-broken").await;
    let peer = peer_of(server.app);
    let meta_bucket = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta_bucket, "config/config.json", b"not a config").await;
    let reload = (ServiceReloadDynamic as i64).to_string();
    let reloaded = peer.signal_service_handler(&mut parameters(&[(PEER_REST_SIGNAL, reload.as_str())])).await.1;
    assert!(!message(reloaded).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_rebalance_metadata_is_read_again_and_the_rebalance_started_on_request() {
    let server = TestServer::start("peer-rebalance").await;
    let peer = peer_of(server.app);
    for start in ["false", "true"] {
        let mut named = parameters(&[(PEER_REST_START_REBALANCE, start)]);
        assert!(peer.load_rebalance_meta_handler(&mut named).await.1.is_none(), "{start}");
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(peer.stop_rebalance_handler(&mut grid::new_mss()).await.1.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tier_configuration_is_read_again_in_the_background_and_a_broken_one_is_kept_out() {
    let server = TestServer::start("peer-tiers-reload").await;
    let peer = peer_of(server.app);
    let tiers = server.app.tiers.tier_config_mgr.read().clone().expect("the tier manager");
    let before = tiers.refreshed_at();
    assert!(peer.load_transition_tier_config_handler(&mut grid::new_mss()).await.1.is_none());
    until(|| tiers.refreshed_at() != before).await;

    let refreshed = tiers.refreshed_at();
    let meta_bucket = server.app.cells.rt.sys_dirs().meta().to_string();
    server.put_object(&meta_bucket, "config/tier-config.bin", b"not a tier config").await;
    reload_tier_config(&server.app.tiers, &*server.objects()).await;
    assert_eq!(tiers.refreshed_at(), refreshed, "a configuration that cannot be read leaves the old one");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ninth_trace_subscriber_is_refused() {
    let server = TestServer::start("peer-trace-limit").await;
    let peer = peer_of(server.app);
    let leave = CancellationToken::new();
    let mut held = Vec::new();
    for _ in 0..8 {
        let (sender, receiver) = mpsc::channel(1);
        server.app.tele.trace.subscribe(admin_types::TRACE_S3, sender, leave.clone(), None).expect("a subscriber below the limit");
        held.push(receiver);
    }
    let (out, _receiver) = mpsc::channel(1);
    let options = serde_json::to_vec(&admin_types::ServiceTraceOpts { s3: true, ..Default::default() }).unwrap();
    let refused = peer.trace_handler(grid::Ctx::background(), options, out).await;
    assert_eq!(message(refused), "the limit of `8` subscribers is reached");
    leave.cancel();
}

fn log_entry(level: &str, text: &str) -> admin_types::logger::log::Entry {
    admin_types::logger::log::Entry { level: level.to_string(), message: text.to_string(), time: s3lite_time::Timestamp::now(), ..Default::default() }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_ninth_console_log_subscriber_is_refused() {
    let server = TestServer::start("peer-console-limit").await;
    let peer = peer_of(server.app);
    let console = server.app.tele.console_sys.read().clone().expect("the console logger");
    let leave = CancellationToken::new();
    let mut held = Vec::new();
    for _ in 0..8 {
        let (sender, receiver) = mpsc::channel(1);
        console.pubsub.subscribe(admin_types::LOG_MASK_ALL, sender, leave.clone(), None).expect("a subscriber below the limit");
        held.push(receiver);
    }
    let (out, _lines) = mpsc::channel(1);
    let refused = peer.console_log_handler(grid::Ctx::background(), parameters(&[]), out).await;
    assert_eq!(message(refused), "the limit of `8` subscribers is reached");
    leave.cancel();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_console_log_sends_only_the_kinds_a_peer_asked_for() {
    let server = TestServer::start("peer-console-kinds").await;
    let console = server.app.tele.console_sys.read().clone().expect("the console logger");
    let peer = Arc::new(peer_of(server.app));
    let ctx = grid::Ctx::background().child();
    let (out, mut lines) = mpsc::channel(16);
    let errors_only = admin_types::LOG_MASK_ERROR.0.to_string();
    let running = tokio::spawn({
        let (peer, ctx) = (peer.clone(), ctx.clone());
        async move { peer.console_log_handler(ctx, parameters(&[(PEER_REST_LOG_MASK, errors_only.as_str())]), out).await }
    });
    until(|| console.pubsub.subscribers() > 0).await;
    let _ = console.deliver_entry(&Ctx::background(), &log_entry("INFO", "routine message")).await;
    let _ = console.deliver_entry(&Ctx::background(), &log_entry("ERROR", "disk failed")).await;
    // The logs of the other tests of the process come through the same console: read until the entry of this test.
    let mut seen = String::new();
    while !seen.contains("disk failed") {
        let line = tokio::time::timeout(Duration::from_secs(5), lines.recv()).await.expect("a line in five seconds").expect("a line");
        seen += &String::from_utf8_lossy(line.0.as_deref().unwrap_or_default());
    }
    assert!(!seen.contains("routine message"), "{seen}");
    ctx.cancel();
    running.await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_console_log_ends_when_its_context_is_canceled_while_the_peer_does_not_read() {
    let server = TestServer::start("peer-console-stalled").await;
    let console = server.app.tele.console_sys.read().clone().expect("the console logger");
    let peer = Arc::new(peer_of(server.app));
    let ctx = grid::Ctx::background().child();
    // The channel holds one line and nobody reads it: the second line keeps the handler waiting in its send.
    let (out, _lines) = mpsc::channel(1);
    let running = tokio::spawn({
        let (peer, ctx) = (peer.clone(), ctx.clone());
        async move { peer.console_log_handler(ctx, parameters(&[]), out).await }
    });
    until(|| console.pubsub.subscribers() > 0).await;
    for number in 0..4 {
        let _ = console.deliver_entry(&Ctx::background(), &log_entry("ERROR", &format!("line {number} that nobody reads"))).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!running.is_finished(), "the handler waits for the peer");
    ctx.cancel();
    let ended = tokio::time::timeout(Duration::from_secs(5), running).await.expect("the call ends with its context").unwrap();
    assert_eq!(message(ended), "context canceled");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_console_log_ends_quietly_when_the_peer_stops_reading() {
    let server = TestServer::start("peer-console-gone").await;
    let console = server.app.tele.console_sys.read().clone().expect("the console logger");
    let peer = Arc::new(peer_of(server.app));
    let (out, lines) = mpsc::channel(1);
    let running = tokio::spawn({
        let peer = peer.clone();
        async move { peer.console_log_handler(grid::Ctx::background(), parameters(&[]), out).await }
    });
    until(|| console.pubsub.subscribers() > 0).await;
    drop(lines);
    let _ = console.deliver_entry(&Ctx::background(), &log_entry("ERROR", "nobody reads this")).await;
    assert!(running.await.unwrap().is_none());
}

#[tokio::test]
async fn the_console_log_says_when_its_subscription_ended_before_the_peer_left() {
    // The subscription ends when its context ends, in a race with the call noticing the context: the end of the channel is
    // made by hand here so that the test does not depend on who is first.
    let (sender, entries) = mpsc::channel(1);
    drop(sender);
    let (out, _lines) = mpsc::channel(1);
    let ended = stream_console_log(&grid::Ctx::background(), admin_types::LOG_MASK_ALL.0 as isize, entries, &out).await;
    assert_eq!(message(ended), "console log channel closed");
}
