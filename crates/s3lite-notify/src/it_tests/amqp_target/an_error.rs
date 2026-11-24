use crate::it_tests::common::{TempDir, clean, dead_addr, ev, wait_for};
use parking_lot::Mutex;
use crate::internal::event::target;
use crate::internal::event::target::{AMQPArgs, AMQPTarget};
use std::io::Read;
use std::net::TcpStream;
use std::sync::Arc;
use crate::it_tests::amqp_target::constants::FRAME_END;
use crate::it_tests::amqp_target::published::Published;
use crate::it_tests::amqp_target::behaviour::Behaviour;
use crate::it_tests::amqp_target::broker::Broker;
use crate::it_tests::amqp_target::session::Session;

fn frame(kind: u8, channel: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend_from_slice(&channel.to_be_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out.push(FRAME_END);
    out
}

pub(super) fn method(channel: u16, class: u16, method: u16, arguments: &[u8]) -> Vec<u8> {
    let mut payload = class.to_be_bytes().to_vec();
    payload.extend_from_slice(&method.to_be_bytes());
    payload.extend_from_slice(arguments);
    frame(1, channel, &payload)
}

pub(super) fn long_string(text: &str) -> Vec<u8> {
    let mut out = (text.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(text.as_bytes());
    out
}

pub(super) fn short_string_at(bytes: &[u8], at: usize) -> (String, usize) {
    let length = bytes[at] as usize;
    (String::from_utf8_lossy(&bytes[at + 1..at + 1 + length]).to_string(), at + 1 + length)
}

pub(super) fn long_string_at(bytes: &[u8], at: usize) -> (Vec<u8>, usize) {
    let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    (bytes[at + 4..at + 4 + length].to_vec(), at + 4 + length)
}

pub(super) fn read_frame(connection: &mut TcpStream) -> Option<(u8, u16, Vec<u8>)> {
    let mut header = [0_u8; 7];
    connection.read_exact(&mut header).ok()?;
    let mut payload = vec![0_u8; u32::from_be_bytes(header[3..7].try_into().unwrap()) as usize + 1];
    connection.read_exact(&mut payload).ok()?;
    payload.pop();
    Some((header[0], u16::from_be_bytes([header[1], header[2]]), payload))
}

/// channel.close with a precondition failure for the method (class, method) of the client.
pub(super) fn close_channel(channel: u16, refused: (u16, u16)) -> Vec<u8> {
    let mut close = 406_u16.to_be_bytes().to_vec();
    close.extend_from_slice(&[17]);
    close.extend_from_slice(b"PRECONDITION_FAIL");
    close.extend_from_slice(&refused.0.to_be_bytes());
    close.extend_from_slice(&refused.1.to_be_bytes());
    method(channel, 20, 40, &close)
}

/// connection.close with a resource error, as a broker that has no channel to give.
pub(super) fn close_connection() -> Vec<u8> {
    let mut close = 506_u16.to_be_bytes().to_vec();
    close.extend_from_slice(&[14]);
    close.extend_from_slice(b"RESOURCE_ERROR");
    close.extend_from_slice(&20_u16.to_be_bytes());
    close.extend_from_slice(&10_u16.to_be_bytes());
    method(0, 10, 50, &close)
}

pub(super) fn serve(connection: TcpStream, published: &Mutex<Vec<Published>>, logins: &Mutex<Vec<(Vec<u8>, String)>>, exchanges: &Mutex<Vec<(String, String)>>, behaviour: &Mutex<Behaviour>) {
    let mut session = Session { connection, published, logins, exchanges, behaviour, response: Vec::new(), pending: None, confirms: false, delivery_tags: std::collections::HashMap::new() };
    session.run();
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

pub(super) fn args_for(address: &str) -> AMQPArgs {
    AMQPArgs { enable: true, url: format!("amqp://{address}/"), exchange: "events".to_string(), routing_key: "key".to_string(), exchange_type: "direct".to_string(), delivery_mode: 2, ..Default::default() }
}

pub(super) fn target_for(address: &str, tweak: impl FnOnce(&mut AMQPArgs)) -> Arc<AMQPTarget> {
    let mut args = args_for(address);
    tweak(&mut args);
    target::new_amqp_target("1", args, quiet()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_event_is_published_to_the_exchange_with_the_routing_key() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, |args| {
        args.durable = true;
        args.auto_deleted = true;
        args.internal = true;
        args.mandatory = true;
    });
    assert_eq!(target.name(), "1:amqp");
    assert!(target.store().is_none());
    assert!(target.is_active().unwrap());
    target.save(ev("photos", "holiday%20pics/cat.png")).unwrap();
    wait_for("the publish", || !broker.published.lock().is_empty());
    let message = broker.published.lock()[0].clone();
    assert_eq!((message.exchange.as_str(), message.routing_key.as_str()), ("events", "key"));
    let record: serde_json::Value = serde_json::from_slice(&message.body).unwrap();
    assert_eq!(record["Key"], "photos/holiday pics/cat.png");
    let header = String::from_utf8_lossy(&message.header).to_string();
    assert!(header.contains("application/json") && header.contains("minio-bucket") && header.contains("photos"), "{header}");
    assert_eq!(broker.exchanges.lock()[0], ("events".to_string(), "direct".to_string()));
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn publisher_confirms_are_awaited_and_a_negative_one_is_an_error() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, |args| args.publisher_confirms = true);
    target.save(ev("b", "k")).unwrap();
    broker.behaviour.lock().nack = true;
    let error = target.save(ev("b", "k")).unwrap_err().to_string();
    assert!(error.starts_with("failed delivery of delivery tag"), "{error}");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_credentials_and_the_virtual_host_are_sent_with_the_login() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, |args| args.url = format!("amqp://events:s3cret@{}/tenant", broker.address));
    assert!(target.is_active().unwrap());
    let (response, vhost) = broker.logins.lock()[0].clone();
    assert_eq!(response, b"\0events\0s3cret");
    assert_eq!(vhost, "tenant");
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_exchange_declaration_is_an_error_and_no_wait_does_not_wait() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, |_| {});
    broker.behaviour.lock().refuse_exchange = true;
    assert!(target.save(ev("b", "k")).is_err());
    broker.behaviour.lock().refuse_exchange = false;
    let no_wait = target_for(&broker.address, |args| args.no_wait = true);
    no_wait.save(ev("b", "k")).unwrap();
    target.close().unwrap();
    no_wait.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_broker_nobody_listens_at_is_an_error() {
    let _e = clean();
    let target = target_for(&dead_addr(), |_| {});
    assert!(target.is_active().is_err());
    assert!(target.save(ev("b", "k")).is_err());
    target.close().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_a_queue_directory_events_are_stored_and_replayed_to_the_broker() {
    let _e = clean();
    let broker = Broker::start();
    let directory = TempDir::new("amqp");
    let target = target_for(&broker.address, |args| args.queue_dir = directory.path());
    assert!(target.store().is_some());
    target.save(ev("b", "queued")).unwrap();
    wait_for("the replay", || !broker.published.lock().is_empty());
    let missing = s3lite_logger::internal::store::Key { name: "gone".to_string(), extension: s3lite_bucket_rules::internal::event::STORE_EXTENSION.to_string(), item_count: 1, compress: false };
    target.send_from_store(missing).unwrap();
    target.close().unwrap();
}

#[test]
fn a_queue_directory_that_cannot_be_opened_is_an_error() {
    let _e = clean();
    let directory = TempDir::new("amqp-file");
    let blocker = directory.0.join("blocker");
    std::fs::write(&blocker, b"x").unwrap();
    let mut args = args_for("127.0.0.1:1");
    args.queue_dir = blocker.to_string_lossy().to_string();
    let error = target::new_amqp_target("2", args, quiet()).err().expect("the queue cannot be opened").to_string();
    assert!(error.starts_with("unable to initialize the queue store of AMQP `2`"), "{error}");
}

/// The arguments a stored configuration with this `url` member deserializes to.
pub(super) fn stored_with_url(url: serde_json::Value) -> AMQPArgs {
    let mut stored = serde_json::to_value(AMQPArgs::default()).unwrap();
    stored["url"] = url;
    serde_json::from_value(stored).unwrap()
}

#[test]
fn the_url_may_also_be_stored_as_the_object_of_the_old_configuration() {
    let text = serde_json::json!("amqp://broker.test:5672/");
    assert_eq!(stored_with_url(text).url, "amqp://broker.test:5672/");
    let object = serde_json::json!({"Scheme": "amqps", "Host": "broker.test", "Port": 5671, "Username": "events", "Password": "s3cret", "Vhost": "tenant"});
    assert_eq!(stored_with_url(object).url, "amqps://events:s3cret@broker.test/tenant");
    let other_port = serde_json::json!({"Scheme": "amqp", "Host": "broker.test", "Port": 5673, "Username": "guest", "Password": "guest", "Vhost": "/"});
    assert_eq!(stored_with_url(other_port).url, "amqp://broker.test:5673/");
    assert_eq!(stored_with_url(serde_json::json!({})).url, "");
    assert_eq!(stored_with_url(serde_json::json!({"Scheme": "amqp", "Host": "bad host"})).url, "");
    let user_only = serde_json::json!({"Scheme": "amqp", "Host": "broker.test", "Port": 5672, "Username": "events", "Password": "guest", "Vhost": ""});
    assert_eq!(stored_with_url(user_only).url, "amqp://events@broker.test/");
}

#[test]
fn the_url_is_validated_when_the_target_is_enabled() {
    let mut args = args_for("broker.test:5672");
    args.ensure_valid().unwrap();
    args.url = "not a url".to_string();
    assert!(args.ensure_valid().is_err());
    args.url = "amqp://broker.test/".to_string();
    args.queue_dir = "relative".to_string();
    assert_eq!(args.ensure_valid().unwrap_err().to_string(), "queueDir path should be absolute");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_key_with_a_broken_escape_is_an_error_of_the_save() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, |_| {});
    assert!(target.save(ev("b", "100%")).is_err());
    target.close().unwrap();
}

pub(super) fn recording_logger() -> (s3lite_logger::internal::logger::LogOnce, Arc<Mutex<Vec<String>>>) {
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let seen = lines.clone();
    (Arc::new(move |_ctx, error, _id, _kind| seen.lock().push(error.map(ToString::to_string).unwrap_or_default())), lines)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_connection_the_broker_dropped_is_replaced_by_a_new_one() {
    let _e = clean();
    let broker = Broker::start();
    let target = target_for(&broker.address, |_| {});
    target.save(ev("b", "first")).unwrap();
    broker.hang_up();
    wait_for("the second event to get through a new connection", || target.save(ev("b", "second")).is_ok());
    assert!(broker.published.lock().len() >= 2);
    assert!(broker.logins.lock().len() >= 2, "a second connection was opened");
    target.close().unwrap();
}
