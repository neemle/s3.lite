//! The console log as a log target: it can be cancelled and be told from the other targets.
use crate::console_logger::{HTTPConsoleLoggerSys, RingRing, new_console_logger};
use s3lite_admin_types::logger::log;
use s3lite_admin_types::{LOG_KIND_EVENT, LOG_KIND_WARNING, LOG_MASK_ALL, LOG_MASK_WARNING};
use s3lite_ctx::Ctx;
use s3lite_logsink::internal::logger::Target;
use s3lite_time::Timestamp;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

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

#[derive(Clone, Default)]
struct Output(Arc<Mutex<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn entry(level: &str, message: &str) -> log::Entry {
    log::Entry {
        level: level.into(),
        message: message.into(),
        time: Timestamp::from_secs_nanos(1_700_000_000, 0),
        ..Default::default()
    }
}

#[tokio::test]
async fn console_delivery_records_latest_entries_in_order_and_filters_history() {
    let ctx = Ctx::background();
    let output = Output::default();
    let sys = new_console_logger(&ctx, Box::new(output.clone()));
    *sys.log_buf.lock() = RingRing::new(3);
    let target: &dyn Target = &*sys;
    target.initialize(&ctx).await.unwrap();
    assert!(target.is_online(&ctx));
    assert!(target.endpoint().is_empty());
    assert_eq!(target.string(), s3lite_logsink::internal::logger::CONSOLE_LOGGER_TGT);
    assert_eq!(
        target.type_(),
        s3lite_logsink::internal::logger::target::loggertypes::TARGET_CONSOLE
    );
    assert!(sys.content().is_empty());
    assert!(sys.last_entries("", LOG_MASK_ALL, 3).is_empty());
    assert!(!sys.has_log_listeners());

    sys.set_node_name(true, "worker-a:9000").unwrap();
    assert!(sys.set_node_name(true, "worker-a:not-a-port").is_err());
    let first = entry(LOG_KIND_EVENT, "started scan");
    let second = entry(LOG_KIND_WARNING, "retried scan");
    let third = entry(LOG_KIND_WARNING, "resumed scan");
    Target::deliver_entry(target, &ctx, &first).unwrap();
    sys.deliver_entry(&ctx, &second).await.unwrap();
    sys.set_node_name(true, "worker-b:9000").unwrap();
    Target::deliver_entry(target, &ctx, &third).unwrap();
    sys.set_node_name(false, "ignored:9000").unwrap();
    let fourth = entry(LOG_KIND_EVENT, "finished scan");
    Target::deliver_entry(target, &ctx, &fourth).unwrap();

    assert_eq!(sys.content(), [second.clone(), third.clone(), fourth.clone()]);
    let recent = sys.last_entries("", LOG_MASK_ALL, 2);
    assert_eq!((&recent[0].entry, recent[0].node_name.as_str()), (&third, "worker-b"));
    assert_eq!((&recent[1].entry, recent[1].node_name.as_str()), (&fourth, ""));
    let warnings = sys.last_entries("WORKER-A", LOG_MASK_WARNING, 3);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].entry, second);
    let stats = target.stats();
    assert_eq!(
        (stats.total_messages, stats.failed_messages, stats.queue_length),
        (4, 0, 0)
    );
    let captured = output.0.lock().unwrap();
    let rendered = std::str::from_utf8(&captured).unwrap();
    assert!(rendered.contains("started scan"));
    assert!(rendered.contains("finished scan"));
}

struct FailedWriter;

impl Write for FailedWriter {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "console destination closed"))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn console_writer_failure_reaches_the_caller_and_the_entry_remains_available() {
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    let ctx = Ctx::background();
    let sys = new_console_logger(&ctx, Box::new(FailedWriter));
    let (sender, mut receiver) = mpsc::channel(1);
    let done = CancellationToken::new();
    sys.pubsub.subscribe(LOG_MASK_ALL, sender, done.clone(), None).unwrap();
    assert!(sys.has_log_listeners());

    let stored = entry(LOG_KIND_EVENT, "background task finished");
    let error = sys.send_entry(&ctx, &stored).unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::BrokenPipe
    );
    assert_eq!(receiver.try_recv().unwrap().entry, stored);
    assert_eq!(sys.content(), [stored]);

    let message = String::from("task summary");
    assert!(sys.send_entry(&ctx, &message).is_err());
    assert_eq!(receiver.try_recv().unwrap().console_msg, message);
    assert_eq!(sys.last_entries("", LOG_MASK_ALL, 1)[0].console_msg, message);
    assert_eq!(sys.content().len(), 1, "raw text is not a structured log entry");
    let stats = sys.stats();
    assert_eq!((stats.total_messages, stats.failed_messages), (2, 2));

    done.cancel();
    assert!(receiver.recv().await.is_none());
    assert!(!sys.has_log_listeners());
}

#[tokio::test]
async fn console_subscription_replays_matching_history_then_filters_live_entries() {
    use crate::console_logger::LogSubscription;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    let ctx = Ctx::background();
    let sys = new_console_logger(&ctx, Box::new(Output::default()));
    let (observer, mut observed) = mpsc::channel(4);
    let observer_done = CancellationToken::new();
    sys.pubsub
        .subscribe(LOG_MASK_ALL, observer, observer_done.clone(), None)
        .unwrap();
    sys.set_node_name(true, "worker-a:9000").unwrap();
    let prior = entry(LOG_KIND_WARNING, "older warning");
    let latest = entry(LOG_KIND_WARNING, "recent warning");
    for record in [&prior, &latest] {
        sys.send_entry(&ctx, record).unwrap();
        assert_eq!(&observed.try_recv().unwrap().entry, record);
    }

    let (sender, mut receiver) = mpsc::channel(2);
    let done = CancellationToken::new();
    sys.subscribe(
        sender,
        done.clone(),
        LogSubscription {
            node: "worker-a",
            last: 1,
            log_kind: LOG_MASK_WARNING,
            filter: Some(Box::new(|info| info.entry.message.starts_with("live"))),
        },
    )
    .await
    .unwrap();
    assert_eq!(receiver.try_recv().unwrap().entry, latest);
    assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));

    let ignored = entry(LOG_KIND_EVENT, "discard this event");
    sys.send_entry(&ctx, &ignored).unwrap();
    let accepted = entry(LOG_KIND_EVENT, "live scan finished");
    sys.send_entry(&ctx, &accepted).unwrap();
    assert_eq!(receiver.try_recv().unwrap().entry, accepted);
    assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));

    done.cancel();
    assert!(receiver.recv().await.is_none());
    assert!(sys.has_log_listeners());
    observer_done.cancel();
    while observed.recv().await.is_some() {}
    assert!(!sys.has_log_listeners());
}

#[tokio::test]
async fn console_subscription_uses_default_replay_limit_for_zero_and_oversized_requests() {
    use crate::console_logger::{DEFAULT_LOG_BUFFER_COUNT, LogSubscription};
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    let ctx = Ctx::background();
    let sys = new_console_logger(&ctx, Box::new(Output::default()));
    *sys.log_buf.lock() = RingRing::new(2);
    let (observer, _observed) = mpsc::channel(2);
    let observer_done = CancellationToken::new();
    sys.pubsub
        .subscribe(LOG_MASK_ALL, observer, observer_done.clone(), None)
        .unwrap();
    let first = entry(LOG_KIND_EVENT, "first");
    let next = entry(LOG_KIND_EVENT, "next");
    sys.send_entry(&ctx, &first).unwrap();
    sys.send_entry(&ctx, &next).unwrap();

    for last in [0, DEFAULT_LOG_BUFFER_COUNT as i32 + 1] {
        let (sender, mut receiver) = mpsc::channel(2);
        let done = CancellationToken::new();
        sys.subscribe(
            sender,
            done.clone(),
            LogSubscription {
                node: "",
                last,
                log_kind: LOG_MASK_ALL,
                filter: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(receiver.try_recv().unwrap().entry, first);
        assert_eq!(receiver.try_recv().unwrap().entry, next);
        done.cancel();
        assert!(receiver.recv().await.is_none());
    }
    observer_done.cancel();
}

#[tokio::test]
async fn canceling_backpressured_console_replay_does_not_install_a_listener() {
    use crate::console_logger::LogSubscription;
    use tokio::sync::mpsc;
    use tokio_util::sync::CancellationToken;

    let ctx = Ctx::background();
    let sys = new_console_logger(&ctx, Box::new(Output::default()));
    let (observer, mut observed) = mpsc::channel(2);
    let observer_done = CancellationToken::new();
    sys.pubsub
        .subscribe(LOG_MASK_ALL, observer, observer_done.clone(), None)
        .unwrap();
    sys.send_entry(&ctx, &entry(LOG_KIND_EVENT, "history")).unwrap();

    let (sender, mut receiver) = mpsc::channel(1);
    let buffered = log::Info {
        entry: entry(LOG_KIND_EVENT, "already queued"),
        ..Default::default()
    };
    sender.try_send(buffered.clone()).unwrap();
    let done = CancellationToken::new();
    done.cancel();
    sys.subscribe(
        sender,
        done,
        LogSubscription {
            node: "",
            last: 1,
            log_kind: LOG_MASK_ALL,
            filter: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(receiver.try_recv().unwrap(), buffered);
    assert!(receiver.recv().await.is_none());
    assert_eq!(sys.pubsub.subscribers(), 1);
    observer_done.cancel();
    while observed.recv().await.is_some() {}
    assert!(!sys.has_log_listeners());
}

#[test]
fn a_foreign_console_entry_records_the_failure_without_a_structured_history_item() {
    let ctx = Ctx::background();
    let output = Output::default();
    let sys = new_console_logger(&ctx, Box::new(output.clone()));

    assert!(sys.send_entry(&ctx, &42u64).is_err());
    assert!(output.0.lock().unwrap().is_empty());
    assert!(sys.content().is_empty());
    assert!(sys.last_entries("", LOG_MASK_ALL, 1).is_empty());
    assert_eq!((sys.stats().total_messages, sys.stats().failed_messages), (1, 1));
}
