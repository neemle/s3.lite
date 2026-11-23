use crate::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target;
use s3lite_notify::internal::event::target::{AMQPArgs, AMQPTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use crate::amqp_target::broker::Broker;
use crate::amqp_target::an_error::{args_for, recording_logger, stored_with_url, target_for};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broker_that_refuses_publisher_confirms_or_channels_is_an_error() {
    let _e = clean();
    let broker = Broker::start();
    broker.behaviour.lock().refuse_confirms = true;
    let confirming = target_for(&broker.address, |args| args.publisher_confirms = true);
    assert!(confirming.save(ev("b", "k")).is_err());
    assert!(broker.published.lock().is_empty());
    broker.behaviour.lock().refuse_confirms = false;
    let target = target_for(&broker.address, |_| {});
    target.save(ev("b", "first")).unwrap();
    broker.behaviour.lock().refuse_channels = true;
    assert!(target.save(ev("b", "second")).is_err());
    assert_eq!(broker.published.lock().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_connection_is_logged_when_the_target_starts() {
    let _e = clean();
    let (logger, lines) = recording_logger();
    let target = target::new_amqp_target("6", args_for(&dead_addr()), logger).unwrap();
    assert!(target.is_active().is_err());
    assert_eq!(lines.lock().len(), 1, "{:?}", lines.lock());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_full_queue_refuses_the_next_event_and_an_offline_broker_keeps_the_stored_ones() {
    let _e = clean();
    let directory = TempDir::new("amqp-full");
    let target = target_for(&dead_addr(), |args| {
        args.queue_dir = directory.path();
        args.queue_limit = 1;
    });
    // no replay may run in the background: the test drives the replay of the stored event itself
    target.quit_ch.cancel();
    target.save(ev("b", "one")).unwrap();
    assert!(target.save(ev("b", "two")).unwrap_err().to_string().contains("limit"));
    let key = target.store().unwrap().list_all().pop().unwrap();
    assert!(target.send_from_store(key).is_err());
    assert_eq!(target.store().unwrap().length(), 1, "an event that could not be sent stays queued");
    target.close().unwrap();
}

#[test]
fn a_stored_url_that_is_no_text_or_object_is_an_error_and_odd_objects_have_a_form() {
    let mut stored = serde_json::to_value(AMQPArgs::default()).unwrap();
    stored["url"] = serde_json::json!(5);
    assert!(serde_json::from_value::<AMQPArgs>(stored).is_err());
    assert_eq!(stored_with_url(serde_json::json!({"Host": "broker.test"})).url, "");
    let wrong_scheme = serde_json::json!({"Scheme": "tcp", "Host": "broker.test", "Port": 5672, "Username": "guest", "Password": "guest", "Vhost": "/"});
    assert_eq!(stored_with_url(wrong_scheme).url, "tcp://broker.test:5672/");
    let password_only = serde_json::json!({"Scheme": "amqp", "Host": "broker.test", "Port": 5672, "Username": "guest", "Password": "s3cret", "Vhost": "/"});
    assert_eq!(stored_with_url(password_only).url, "amqp://guest:s3cret@broker.test/");
    let port_zero = serde_json::json!({"Scheme": "amqp", "Host": "broker.test", "Port": 0, "Username": "guest", "Password": "guest", "Vhost": "/"});
    assert_eq!(stored_with_url(port_zero).url, "amqp://broker.test/");
    let port_too_big = serde_json::json!({"Scheme": "amqp", "Host": "broker.test", "Port": 70000, "Username": "guest", "Password": "guest", "Vhost": "/"});
    assert_eq!(stored_with_url(port_too_big).url, "amqp://broker.test/");
}

#[test]
fn a_relative_queue_directory_is_refused_and_an_absolute_one_is_not() {
    let mut args = args_for("broker.test:5672");
    args.queue_dir = "/absolute/queue".to_string();
    args.ensure_valid().unwrap();
    args.queue_dir = "relative".to_string();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tls_handshake_a_plain_broker_cannot_complete_is_not_logged_as_a_refusal() {
    let _e = clean();
    crate::common::install_crypto_provider();
    let broker = Broker::start();
    let (logger, lines) = recording_logger();
    let mut args = args_for(&broker.address);
    args.url = format!("amqps://{}/", broker.address);
    let target = target::new_amqp_target("7", args, logger).unwrap();
    assert!(target.is_active().is_err());
    assert!(lines.lock().is_empty(), "{:?}", lines.lock());
    target.close().unwrap();
}
