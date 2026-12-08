use super::super::new_amqp_target;
use super::{AMQPArgs, AMQPTarget, AmqpPublisher, Publication, event, store};

#[path = "amqp_lifecycle_tests.rs"]
mod lifecycle;
use crate::internal::event::target::test_queue_directory::QueueDirectory;
use lapin::options::ExchangeDeclareOptions;
use lapin::types::{AMQPValue, FieldTable};
use lapin::ExchangeKind;
use serde_json::Value;
use std::cell::RefCell;
use std::sync::Arc;

#[test]
fn amqp_event_properties_expose_the_bucket_event_name_and_configured_delivery_mode() {
    let args = AMQPArgs {
        enable: true,
        url: "amqp://queue.example:5672/archive".into(),
        delivery_mode: 2,
        ..Default::default()
    };
    args.ensure_valid().unwrap();
    let target = new_amqp_target("archive", args, Arc::new(|_, _, _, _| {})).unwrap();
    let mut entry = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    entry.s3.bucket.name = "archive".into();

    let properties = target.publish_properties(&entry);

    let mut expected_headers = FieldTable::default();
    expected_headers.insert("s3lite-bucket".into(), AMQPValue::LongString("archive".into()));
    expected_headers.insert("s3lite-event".into(), AMQPValue::LongString("s3:ObjectCreated:Put".into()));
    assert_eq!(properties.headers().as_ref(), Some(&expected_headers));
    assert_eq!(properties.delivery_mode().as_ref(), Some(&2));
    assert_eq!(properties.content_type().as_ref().unwrap().as_str(), "application/json");
    assert_eq!(target.name(), "archive:amqp");
    assert!(target.store().is_none());
    target.close().unwrap();
    assert!(target.quit_ch.is_cancelled());
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Acknowledged,
    Rejected,
    DeclarationFailed,
    PublishFailed,
    ConfirmationFailed,
}

enum Call {
    Declared {
        exchange: String,
        kind: ExchangeKind,
        options: ExchangeDeclareOptions,
    },
    Published {
        exchange: String,
        routing_key: String,
        mandatory: bool,
        payload: Value,
    },
    Confirmed,
}

struct Broker {
    outcome: Outcome,
    calls: RefCell<Vec<Call>>,
}

impl Broker {
    fn new(outcome: Outcome) -> Self {
        Self { outcome, calls: RefCell::default() }
    }
}

impl AmqpPublisher for Broker {
    type Confirmation = ();

    fn declare_event_exchange(
        &self,
        exchange: &str,
        kind: ExchangeKind,
        options: ExchangeDeclareOptions,
    ) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(Call::Declared { exchange: exchange.into(), kind, options });
        anyhow::ensure!(self.outcome != Outcome::DeclarationFailed, "exchange declaration refused");
        Ok(())
    }

    fn publish_event(&self, request: Publication<'_>) -> anyhow::Result<()> {
        self.calls.borrow_mut().push(Call::Published {
            exchange: request.exchange.into(),
            routing_key: request.routing_key.into(),
            mandatory: request.options.mandatory,
            payload: serde_json::from_slice(request.payload)?,
        });
        anyhow::ensure!(self.outcome != Outcome::PublishFailed, "publish rejected");
        Ok(())
    }

    fn await_confirmation(&self, _: ()) -> anyhow::Result<bool> {
        self.calls.borrow_mut().push(Call::Confirmed);
        anyhow::ensure!(self.outcome != Outcome::ConfirmationFailed, "confirmation channel closed");
        Ok(self.outcome != Outcome::Rejected)
    }
}

fn delivery_args(confirms: bool) -> AMQPArgs {
    AMQPArgs {
        enable: true,
        url: "amqp://queue.example:5672/archive".into(),
        exchange: "archive-events".into(),
        exchange_type: "topic".into(),
        routing_key: "object.created".into(),
        durable: true,
        mandatory: true,
        publisher_confirms: confirms,
        ..Default::default()
    }
}

fn delivery_target(confirms: bool) -> Arc<AMQPTarget> {
    new_amqp_target("archive", delivery_args(confirms), Arc::new(|_, _, _, _| {})).unwrap()
}

fn event_for(object: &str) -> event::Event {
    let mut entry = event::Event {
        event_name: event::OBJECT_CREATED_PUT,
        ..Default::default()
    };
    entry.s3.bucket.name = "archive".into();
    entry.s3.object.key = object.into();
    entry
}

#[test]
fn amqp_declares_the_configured_exchange_before_publishing_the_event() {
    let broker = Broker::new(Outcome::Acknowledged);

    delivery_target(true).send_with(event_for("daily%2Freport+final"), &broker).unwrap();

    let calls = broker.calls.borrow();
    let [
        Call::Declared { exchange, kind, options },
        Call::Published { exchange: published_to, routing_key, mandatory, payload },
        Call::Confirmed,
    ] = calls.as_slice() else { panic!("expected declaration, publish, and acknowledgement") };
    assert_eq!(exchange, "archive-events");
    assert!(matches!(kind, ExchangeKind::Custom(kind) if kind == "topic"));
    assert!(options.durable);
    assert_eq!(published_to, exchange);
    assert_eq!(routing_key, "object.created");
    assert!(*mandatory);
    assert_eq!(payload["Key"], "archive/daily/report final");
    assert_eq!(payload["Records"][0]["eventName"], "s3:ObjectCreated:Put");
}

#[test]
fn amqp_only_waits_for_an_acknowledgement_when_configured_to_do_so() {
    let broker = Broker::new(Outcome::Rejected);

    delivery_target(false).send_with(event_for("daily/report"), &broker).unwrap();

    assert!(matches!(broker.calls.borrow().as_slice(), [Call::Declared { .. }, Call::Published { .. }]));
}

#[test]
fn amqp_stops_at_the_first_failed_delivery_step() {
    let target = delivery_target(true);
    for (outcome, expected, step) in [
        (Outcome::DeclarationFailed, "exchange declaration refused", 1),
        (Outcome::PublishFailed, "publish rejected", 2),
        (Outcome::ConfirmationFailed, "confirmation channel closed", 3),
        (Outcome::Rejected, "failed delivery of delivery tag: 0", 3),
    ] {
        let broker = Broker::new(outcome);
        let error = target.send_with(event_for("daily/report"), &broker).unwrap_err();
        assert_eq!(error.to_string(), expected);
        assert_eq!(broker.calls.borrow().len(), step);
    }

    let broker = Broker::new(Outcome::Acknowledged);
    let error = target.send_with(event_for("bad%escape"), &broker).unwrap_err();
    assert!(error.to_string().contains("invalid URL escape"));
    assert!(broker.calls.borrow().is_empty());
}

#[test]
fn amqp_replay_acknowledges_the_disk_queue_only_after_publisher_confirmation() {
    use store::Store;

    let directory = QueueDirectory::new();
    let queue = store::new_queue_store::<event::Event>(&directory.path().to_string_lossy(), 4, event::STORE_EXTENSION);
    queue.open().unwrap();
    let mut target = new_amqp_target("archive", delivery_args(true), Arc::new(|_, _, _, _| {})).unwrap();
    Arc::get_mut(&mut target).unwrap().store = Some(Arc::new(queue));
    let target_name: &dyn store::Target = target.as_ref();
    assert_eq!(target_name.name(), "archive:amqp");
    target.save(event_for("archive%2Fnew")).unwrap();
    let queue = target.store().unwrap();
    let keys = queue.list_all();
    assert_eq!(keys.len(), 1);

    let refused = Broker::new(Outcome::Rejected);
    assert!(target.send_stored_with(&keys[0], &refused).is_err());
    assert_eq!(queue.list_all(), keys);
    let accepted = Broker::new(Outcome::Acknowledged);
    target.send_stored_with(&keys[0], &accepted).unwrap();
    target.send_stored_with(&keys[0], &accepted).unwrap();
    target.close().unwrap();

    assert!(queue.list_all().is_empty());
    assert_eq!(accepted.calls.borrow().len(), 3);
}

#[test]
fn amqp_requires_an_absolute_path_for_its_disk_queue() {
    let mut args = AMQPArgs { queue_dir: "spool/amqp".into(), ..delivery_args(false) };

    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
    let directory = QueueDirectory::new();
    args.queue_dir = directory.path().to_string_lossy().into_owned();
    args.ensure_valid().unwrap();
}

#[test]
fn amqp_reports_a_spool_parent_that_is_occupied_by_a_file() {
    let directory = QueueDirectory::new();
    let occupied = directory.path().join("occupied");
    std::fs::write(&occupied, b"occupied").unwrap();
    let args = AMQPArgs { queue_dir: occupied.to_string_lossy().into_owned(), ..delivery_args(false) };

    let error = new_amqp_target("archive", args, Arc::new(|_, _, _, _| {})).err().unwrap();

    assert!(error.to_string().contains("unable to initialize the queue store of AMQP `archive`"));
    assert_eq!(std::fs::read(occupied).unwrap(), b"occupied");
}
