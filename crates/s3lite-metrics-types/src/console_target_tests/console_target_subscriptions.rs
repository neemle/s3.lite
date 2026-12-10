use super::*;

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
