use super::*;

#[test]
fn nats_replay_keeps_a_failed_event_and_removes_it_after_delivery() {
    use store::{Store, Target};

    let directory = ScratchDir::new();
    let queue = Arc::new(store::new_queue_store::<event::Event>(
        &directory.path().to_string_lossy(),
        10,
        event::STORE_EXTENSION,
    ));
    queue.open().unwrap();
    let (mut target, broker) = connected_target(args());
    target.store = Some(queue.clone());
    assert_eq!(Target::name(&target), "archive:nats");

    target.save(created_event()).unwrap();
    let [key]: [store::Key; 1] = queue.list_all().try_into().unwrap();
    assert!(broker.0.lock().unwrap().deliveries.is_empty());
    broker.0.lock().unwrap().plain_error = Some(PublishErrorKind::MaxPayloadExceeded);
    let error = Target::send_from_store(&target, key.clone()).unwrap_err();
    assert_eq!(
        error.downcast_ref::<PublishError>().unwrap().kind(),
        PublishErrorKind::MaxPayloadExceeded
    );
    assert_eq!(queue.list_all(), [key.clone()]);

    Target::send_from_store(&target, key.clone()).unwrap();
    Target::send_from_store(&target, key).unwrap();

    assert_eq!(queue.length(), 0);
    assert_eq!(broker.0.lock().unwrap().deliveries.len(), 1);
}

pub(super) struct ScratchDir(PathBuf);

impl ScratchDir {
    pub(super) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "s3lite-notify-nats-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn connected_target(args: NATSArgs) -> (NATSTarget, Broker) {
    let broker = Broker::default();
    let dialed: Connection = Arc::new(broker.clone());
    let mut target = NATSTarget::new("archive", args, silent_logger(), None);
    target.dial = Arc::new(move |_, _| Ok(dialed.clone()));
    (target, broker)
}

pub(super) fn assert_not_connected(error: anyhow::Error) {
    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
}

pub(super) fn silent_logger() -> crate::internal::logger::LogOnce {
    Arc::new(|_, _, _, _| {})
}

pub(super) fn jetstream_args() -> NATSArgs {
    let mut args = args();
    args.jet_stream.enable = true;
    args
}

pub(super) fn args() -> NATSArgs {
    NATSArgs {
        enable: true,
        address: parse_host("broker.example:4222").unwrap(),
        subject: "objects.created".into(),
        ..Default::default()
    }
}

pub(super) fn created_event() -> event::Event {
    let mut event = event::Event {
        event_name: event::parse_name("s3:ObjectCreated:Put").unwrap(),
        ..Default::default()
    };
    event.s3.bucket.name = "archive".into();
    event.s3.object.key = "daily/report".into();

    event
}

#[test]
fn a_closed_nats_target_refuses_to_dial_a_connection() {
    let mut target = NATSTarget::new("archive", args(), Arc::new(|_, _, _, _| {}), None);
    let attempts = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&attempts);
    target.dial = Arc::new(move |_, _| {
        seen.fetch_add(1, Ordering::SeqCst);
        Err(io::Error::from(io::ErrorKind::ConnectionRefused).into())
    });
    target.quit_ch.cancel();

    let error = target.init_nats().unwrap_err();

    assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    assert_eq!(attempts.load(Ordering::SeqCst), 0, "a closed target must not open a connection");
}
