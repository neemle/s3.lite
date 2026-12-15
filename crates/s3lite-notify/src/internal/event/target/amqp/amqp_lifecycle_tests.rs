use super::super::{AMQPArgs, AMQPTarget, AmqpPublisher, AmqpSession, AmqpSessionChannel, Publication};
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use crate::internal::{event, logger, store};
use crate::prelude::Result;
use s3lite_logger::internal::store::Store;
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Broker {
    calls: Arc<Mutex<Vec<&'static str>>>,
    confirms: Arc<Mutex<VecDeque<bool>>>,
}

impl Broker {
    fn new(confirms: impl IntoIterator<Item = bool>) -> Self {
        Self { calls: Arc::default(), confirms: Arc::new(Mutex::new(confirms.into_iter().collect())) }
    }

    fn record(&self, operation: &'static str) {
        self.calls.lock().unwrap().push(operation);
    }

    fn assert_calls(&self, expected: &[&str]) {
        assert_eq!(*self.calls.lock().unwrap(), expected);
        assert!(self.confirms.lock().unwrap().is_empty());
    }
}

impl AmqpSession for Broker {
    type Channel = Self;

    fn open_event_channel(&self) -> Result<Self> {
        self.record("open channel");
        Ok(self.clone())
    }

    fn close_connection(&self) -> Result<()> {
        self.record("close connection");
        Ok(())
    }
}

impl AmqpSessionChannel for Broker {
    fn enable_event_confirms(&self) -> Result<()> {
        self.record("enable confirms");
        Ok(())
    }

    fn close_event_channel(&self) -> Result<()> {
        self.record("close channel");
        Ok(())
    }
}

impl AmqpPublisher for Broker {
    type Confirmation = ();

    fn declare_event_exchange(
        &self, exchange: &str, _: lapin::ExchangeKind, _: lapin::options::ExchangeDeclareOptions,
    ) -> Result<()> {
        assert_eq!(exchange, "object-events");
        self.record("declare exchange");
        Ok(())
    }

    fn publish_event(&self, publication: Publication<'_>) -> Result<()> {
        assert_eq!(publication.exchange, "object-events");
        assert_eq!(publication.routing_key, "archive");
        let payload: serde_json::Value = serde_json::from_slice(publication.payload).unwrap();
        assert_eq!(payload["Key"], "photos/daily archive.jpg");
        assert_eq!(payload["Records"][0]["s3"]["object"]["key"], "daily%20archive.jpg");
        self.record("publish");
        Ok(())
    }

    fn await_confirmation(&self, _: ()) -> Result<bool> {
        self.record("await confirmation");
        Ok(self.confirms.lock().unwrap().pop_front().unwrap())
    }
}

fn target(
    dial: impl Fn(&str) -> Result<Broker> + Send + Sync + 'static,
    store: Option<Arc<dyn store::Store<event::Event>>>,
    logger_once: logger::LogOnce,
) -> AMQPTarget<Broker> {
    let args = AMQPArgs {
        enable: true,
        url: "amqp://queue.example:5672/archive".into(),
        exchange: "object-events".into(),
        exchange_type: "direct".into(),
        routing_key: "archive".into(),
        publisher_confirms: true,
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    AMQPTarget {
        init_once: Default::default(),
        id: event::TargetID { id: "archive".into(), name: "amqp".into() },
        args,
        conn: Mutex::new(None),
        dial: Box::new(dial),
        store,
        logger_once,
        quit_ch: tokio_util::sync::CancellationToken::new(),
    }
}

fn notification() -> event::Event {
    let mut item = event::Event { event_name: event::OBJECT_CREATED_PUT, ..Default::default() };
    item.s3.bucket.name = "photos".into();
    item.s3.object.key = "daily%20archive.jpg".into();
    item
}

#[test]
fn an_amqp_target_uses_one_connection_for_health_and_confirmed_delivery() {
    let broker = Broker::new([true]);
    let dialed = broker.clone();
    let target = target(move |url| {
        assert_eq!(url, "amqp://queue.example:5672/archive");
        dialed.record("dial");
        Ok(dialed.clone())
    }, None, Arc::new(|_, _, _, _| {}));

    assert!(target.is_active().unwrap());
    target.save(notification()).unwrap();
    target.close().unwrap();
    assert!(target.quit_ch.is_cancelled());
    broker.assert_calls(&[
        "dial", "open channel", "enable confirms", "close channel",
        "open channel", "enable confirms", "declare exchange", "publish", "await confirmation", "close channel",
        "close connection",
    ]);
}

#[test]
fn an_amqp_queue_retries_initial_connection_refusals_and_keeps_events_until_acknowledged() {
    let broker = Broker::new([false, true]);
    let dialed = broker.clone();
    let directory = QueueDirectory::new();
    let queue = store::new_queue_store::<event::Event>(&directory.path().to_string_lossy(), 8, event::STORE_EXTENSION);
    queue.open().unwrap();
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let reports = Arc::new(Mutex::new(Vec::new()));
    let logged = Arc::clone(&reports);
    let target = target(move |_| {
        dialed.record("dial");
        if attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            return Err(io::Error::from(io::ErrorKind::ConnectionRefused).into());
        }
        Ok(dialed.clone())
    }, Some(Arc::new(queue)), Arc::new(move |_, error, id, _| {
        logged.lock().unwrap().push((id.to_string(), error.unwrap().to_string()));
    }));

    let replay = &target as &dyn store::Target;
    assert_eq!(replay.name(), "archive:amqp");
    target.save(notification()).unwrap();
    let queue = target.store().unwrap();
    let [key]: [_; 1] = queue.list_all().try_into().unwrap();

    let refused = replay.send_from_store(key.clone()).unwrap_err();
    assert!(crate::pkg::net::is_conn_refused_err(&refused), "the refusal itself reaches the replay: {refused}");
    assert_eq!(queue.length(), 1);
    let nack = replay.send_from_store(key.clone()).unwrap_err();
    assert!(nack.to_string().contains("failed delivery"));
    assert_eq!(queue.length(), 1);
    replay.send_from_store(key.clone()).unwrap();
    assert_eq!(queue.length(), 0);
    replay.send_from_store(key).unwrap();
    assert_eq!(reports.lock().unwrap().len(), 1, "the refusal of the first start is logged once");
    broker.assert_calls(&[
        "dial", "dial",
        "open channel", "enable confirms", "declare exchange", "publish", "await confirmation", "close channel",
        "open channel", "enable confirms", "declare exchange", "publish", "await confirmation", "close channel",
        "open channel", "enable confirms", "close channel",
    ]);
}

#[test]
fn an_amqp_health_check_dials_when_no_connection_is_cached_yet() {
    // check_active() runs without init(), so the connection slot is still empty and channel() must dial one itself.
    let broker = Broker::new([]);
    let dialed = broker.clone();
    let target = target(move |url| {
        assert_eq!(url, "amqp://queue.example:5672/archive");
        dialed.record("dial");
        Ok(dialed.clone())
    }, None, Arc::new(|_, _, _, _| {}));

    target.check_active().unwrap();

    broker.assert_calls(&["dial", "open channel", "enable confirms", "close channel"]);
    assert!(target.conn.lock().unwrap().is_some(), "the health check keeps the connection it dialed");
}

#[test]
fn a_closed_amqp_target_refuses_a_channel_a_send_and_a_reconnect() {
    let broker = Broker::new([]);
    let dialed = broker.clone();
    let target = target(move |_| Ok(dialed.clone()), None, Arc::new(|_, _, _, _| {}));
    target.quit_ch.cancel();

    let channel = target.channel().map(|_| ()).unwrap_err();
    let send = target.send(notification(), &broker, false).unwrap_err();
    let reconnect = target.init_amqp().unwrap_err();

    for error in [channel, send, reconnect] {
        assert_eq!(error.downcast_ref(), Some(&store::StoreError::NotConnected));
    }
    assert!(broker.calls.lock().unwrap().is_empty(), "a closed target never touches the broker");
    assert!(target.conn.lock().unwrap().is_none(), "a closed target never dials a connection");
}


#[test]
fn closing_an_amqp_target_that_never_connected_cancels_it_without_touching_the_broker() {
    let broker = Broker::new([]);
    let dialed = broker.clone();
    let target = target(move |_| Ok(dialed.clone()), None, Arc::new(|_, _, _, _| {}));

    target.close().unwrap();

    assert!(target.quit_ch.is_cancelled());
    assert!(target.conn.lock().unwrap().is_none());
    broker.assert_calls(&[]);
}
