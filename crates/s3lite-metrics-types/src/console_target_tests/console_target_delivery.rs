use super::*;

#[derive(Clone, Default)]
pub(super) struct Output(pub(super) Arc<Mutex<Vec<u8>>>);

impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub(super) fn entry(level: &str, message: &str) -> log::Entry {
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
