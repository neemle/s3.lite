//! The console log as a log target: it can be cancelled and be told from the other targets.
use crate::console_logger::{HTTPConsoleLoggerSys, RingRing, new_console_logger};
use s3lite_admin_types::logger::log;
use s3lite_admin_types::{LOG_KIND_EVENT, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_WARNING};
use s3lite_ctx::Ctx;
use s3lite_logsink::internal::logger::Target;
use s3lite_time::Timestamp;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

mod console_target_delivery;
mod console_target_subscriptions;
use console_target_delivery::{Output, entry};

#[tokio::test]
async fn the_console_target_cancels_and_is_told_by_its_type() {
    let sys = new_console_logger(&Ctx::background(), Box::new(std::io::sink()));
    let target: &dyn Target = &*sys;
    target.cancel();
    assert!(target.as_any().is::<HTTPConsoleLoggerSys>());
}

#[tokio::test]
async fn the_first_console_subscriber_gets_history_and_live_messages_from_the_registered_target() {
    use crate::console_logger::LogSubscription;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    const CHILD: &str = "S3LITE_METRICS_CONSOLE_SUBSCRIBER_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let binary = std::env::current_exe().unwrap();
        let run = std::process::Command::new(binary).env(CHILD, "1")
            .args(["--exact", "console_target_tests::the_first_console_subscriber_gets_history_and_live_messages_from_the_registered_target"])
            .output().unwrap();
        assert!(run.status.success(), "{}\n{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
        return;
    }

    let ctx = Ctx::background();
    let sys = new_console_logger(&ctx, Box::new(Output::default()));
    let target: &dyn Target = &*sys;
    assert!(!sys.has_log_listeners());
    let startup = entry(LOG_KIND_EVENT, "metadata scan ready");
    target.deliver_entry(&ctx, &startup).unwrap();
    let (sender, mut receiver) = mpsc::channel(2);
    let done = CancellationToken::new();
    let settings = LogSubscription { node: "", last: 1, log_kind: LOG_MASK_ALL, filter: None };
    sys.subscribe(sender, done.clone(), settings).await.unwrap();
    assert_eq!(receiver.try_recv().unwrap().entry, startup);
    let registered = target.as_any().downcast_ref::<HTTPConsoleLoggerSys>().unwrap();
    assert!(std::ptr::eq(registered, &*sys));
    target.cancel();
    let live = entry(LOG_KIND_WARNING, "a drive is awaiting a consistency check");
    target.deliver_entry(&ctx, &live).unwrap();
    assert_eq!(receiver.try_recv().unwrap().entry, live);
    assert_eq!(registered.stats().total_messages, 2);
    done.cancel();
}
