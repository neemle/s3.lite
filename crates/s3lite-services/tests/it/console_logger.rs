//! The console logger: the ring buffer of the last log messages, the statistics of the target and the live subscription of
//! the admin console log stream.
use s3lite_admin_types::logger::log::{Entry, Info};
use s3lite_admin_types::{LOG_MASK_ALL, LOG_MASK_ERROR, LOG_MASK_INFO};
use s3lite_crypto::internal::crypto::Type;
use s3lite_ctx::Ctx;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{
    AppState, BucketMetadataRegistry, BucketQuotaQueries, HTTPConsoleLoggerSys, LogSubscription,
    done, new_console_logger,
};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, SiteReplicationStartup, TierConfigReloading};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_time::Timestamp;
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

fn logger() -> Arc<HTTPConsoleLoggerSys> {
    new_console_logger(&Ctx::background(), Box::new(std::io::sink()))
}

fn entry(level: &str, message: &str) -> Entry {
    Entry { level: level.to_string(), message: message.to_string(), time: Timestamp::now(), ..Default::default() }
}

async fn deliver(logger: &HTTPConsoleLoggerSys, entry: Entry) {
    logger.deliver_entry(&Ctx::background(), &entry).await.expect("delivered");
}

fn subscription(last: i32) -> LogSubscription<'static> {
    LogSubscription { node: "", last, log_kind: LOG_MASK_ALL, filter: None }
}

#[tokio::test]
async fn the_ring_buffer_keeps_the_newest_messages_in_order() {
    let logger = logger();
    for index in 0..10_003 {
        deliver(&logger, entry("ERROR", &format!("message {index}"))).await;
    }
    let content = logger.content();
    assert_eq!(content.len(), 10_000);
    assert_eq!(content.first().unwrap().message, "message 3");
    assert_eq!(content.last().unwrap().message, "message 10002");
    assert_eq!(logger.stats().total_messages, 10_003);
    assert_eq!(logger.stats().failed_messages, 0);
}

#[tokio::test]
async fn plain_text_and_foreign_values_are_counted_and_do_not_show_in_the_content() {
    let logger = logger();
    let ctx = Ctx::background();
    let refused = logger.deliver_entry(&ctx, &"a line of text".to_string()).await.unwrap_err();
    assert!(refused.to_string().contains("Uexpected log entry structure"), "the console target prints log entries only: {refused}");
    assert!(logger.deliver_entry(&ctx, &42_u32).await.is_err());
    assert_eq!(logger.stats().total_messages, 2, "a refused message is counted, and counted as failed");
    assert_eq!(logger.stats().failed_messages, 2);
    assert!(logger.content().is_empty());
}

#[tokio::test]
async fn a_subscriber_gets_the_last_messages_first_and_then_the_live_ones() {
    let logger = logger();
    for index in 0..5 {
        deliver(&logger, entry("ERROR", &format!("old {index}"))).await;
    }
    let (sender, mut receiver) = mpsc::channel::<Info>(16);
    let done = CancellationToken::new();
    logger.subscribe(sender, done.clone(), subscription(3)).await.expect("subscribed");
    for expected in ["old 2", "old 3", "old 4"] {
        assert_eq!(receiver.recv().await.unwrap().entry.message, expected);
    }
    deliver(&logger, entry("ERROR", "live")).await;
    assert_eq!(receiver.recv().await.unwrap().entry.message, "live");
    done.cancel();
}

#[tokio::test]
async fn a_count_that_is_not_positive_or_too_large_replays_the_whole_buffer() {
    let logger = logger();
    for index in 0..4 {
        deliver(&logger, entry("INFO", &format!("m{index}"))).await;
    }
    for last in [0, -1, 1_000_000] {
        let (sender, mut receiver) = mpsc::channel::<Info>(16);
        logger.subscribe(sender, CancellationToken::new(), subscription(last)).await.expect("subscribed");
        let mut messages = Vec::new();
        for _ in 0..4 {
            messages.push(receiver.recv().await.unwrap().entry.message);
        }
        assert_eq!(messages, ["m0", "m1", "m2", "m3"], "last = {last}");
    }
}

#[tokio::test]
async fn the_kind_and_the_node_select_the_replayed_messages() {
    let logger = logger();
    deliver(&logger, entry("ERROR", "an error")).await;
    deliver(&logger, entry("INFO", "an info")).await;
    let (sender, mut receiver) = mpsc::channel::<Info>(16);
    let only_errors = LogSubscription { node: "", last: 10, log_kind: LOG_MASK_ERROR, filter: None };
    logger.subscribe(sender, CancellationToken::new(), only_errors).await.unwrap();
    assert_eq!(receiver.recv().await.unwrap().entry.message, "an error");
    assert!(receiver.try_recv().is_err());

    let (sender, mut receiver) = mpsc::channel::<Info>(16);
    let other_node = LogSubscription { node: "elsewhere", last: 10, log_kind: LOG_MASK_INFO, filter: Some(Box::new(|info: &Info| info.entry.message == "an info")) };
    logger.subscribe(sender, CancellationToken::new(), other_node).await.unwrap();
    assert!(receiver.try_recv().is_err(), "the messages of this node are not for another node");
}

#[tokio::test]
async fn a_subscriber_that_leaves_while_the_replay_waits_for_room_stops_the_replay() {
    let logger = logger();
    for index in 0..3 {
        deliver(&logger, entry("ERROR", &format!("m{index}"))).await;
    }
    let (sender, _receiver) = mpsc::channel::<Info>(1);
    let done = CancellationToken::new();
    let leaving = done.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        leaving.cancel();
    });
    logger.subscribe(sender, done, subscription(3)).await.expect("the replay ends quietly");
}

#[tokio::test]
async fn the_target_describes_itself() {
    let logger = logger();
    let ctx = Ctx::background();
    assert!(logger.is_online(&ctx));
    logger.initialize(&ctx).unwrap();
    logger.cancel();
    assert_eq!(logger.string(), "console+http");
    assert_eq!(logger.endpoint(), "");
    assert_eq!(logger.stats().queue_length, 0);
    assert_eq!(logger.type_(), s3lite_services::internal::logger::target::loggertypes::TARGET_CONSOLE);
}

#[tokio::test]
async fn the_node_name_is_the_host_of_the_local_node_in_a_distributed_setup_only() {
    let logger = logger();
    let app = AppState::new();
    *logger.node_name.lock() = "stale".to_string();
    logger.set_node_name(app.host_ports().node.is_dist_erasure(), &app.host_ports().node.local_node_name()).expect("single node");
    assert_eq!(*logger.node_name.lock(), "");

    app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    *app.cells.rt.local_node_name.write() = "node1.example.net:9000".to_string();
    logger.set_node_name(app.host_ports().node.is_dist_erasure(), &app.host_ports().node.local_node_name()).expect("distributed");
    assert_eq!(*logger.node_name.lock(), "node1.example.net");

    *app.cells.rt.local_node_name.write() = "bad host name:::".to_string();
    assert!(logger.set_node_name(app.host_ports().node.is_dist_erasure(), &app.host_ports().node.local_node_name()).is_err());
}
