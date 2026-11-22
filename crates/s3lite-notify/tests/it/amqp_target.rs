//! The AMQP target against an in-process broker that speaks AMQP 0-9-1 by hand (connection and channel handshake,
//! exchange declaration, publisher confirms, basic.publish with its content frames): publishing with the options of the
//! target, confirms and refusals, credentials and virtual host, an unreachable broker and the persistent queue.
//!
//! Not verified against a real RabbitMQ: TLS (`amqps`), queue bindings and consumers, flow control, mandatory returns
//! and the properties the broker validates.
use crate::common::{clean, dead_addr, ev, wait_for, TempDir};
use parking_lot::Mutex;
use s3lite_notify::internal::event::target::{self, AMQPArgs, AMQPTarget};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

const FRAME_END: u8 = 0xce;

/// One message the broker received.
#[derive(Clone, Debug)]
struct Published {
    exchange: String,
    routing_key: String,
    body: Vec<u8>,
    /// The raw content header (properties included).
    header: Vec<u8>,
}

#[derive(Default)]
struct Behaviour {
    /// Answer every publish with a negative acknowledgement.
    nack: bool,
    /// Refuse exchange declarations by closing the channel.
    refuse_exchange: bool,
    /// Refuse the switch to publisher confirms by closing the channel.
    refuse_confirms: bool,
    /// Refuse to open a channel by closing the connection.
    refuse_channels: bool,
}

struct Broker {
    address: String,
    published: Arc<Mutex<Vec<Published>>>,
    /// The PLAIN response and the vhost of every connection.
    logins: Arc<Mutex<Vec<(Vec<u8>, String)>>>,
    exchanges: Arc<Mutex<Vec<(String, String)>>>,
    behaviour: Arc<Mutex<Behaviour>>,
    /// Every connection that was accepted.
    connections: Arc<Mutex<Vec<TcpStream>>>,
}

impl Broker {
    fn start() -> Broker {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let broker = Broker { address: listener.local_addr().unwrap().to_string(), published: Arc::default(), logins: Arc::default(), exchanges: Arc::default(), behaviour: Arc::default(), connections: Arc::default() };
        let (published, logins, exchanges, behaviour) = (broker.published.clone(), broker.logins.clone(), broker.exchanges.clone(), broker.behaviour.clone());
        let connections = broker.connections.clone();
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                connections.lock().push(connection.try_clone().unwrap());
                let (published, logins, exchanges, behaviour) = (published.clone(), logins.clone(), exchanges.clone(), behaviour.clone());
                std::thread::spawn(move || serve(connection, &published, &logins, &exchanges, &behaviour));
            }
        });
        broker
    }

    /// Drops every connection that is open.
    fn hang_up(&self) {
        for connection in self.connections.lock().drain(..) {
            let _ = connection.shutdown(std::net::Shutdown::Both);
        }
    }
}

fn frame(kind: u8, channel: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![kind];
    out.extend_from_slice(&channel.to_be_bytes());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out.push(FRAME_END);
    out
}

fn method(channel: u16, class: u16, method: u16, arguments: &[u8]) -> Vec<u8> {
    let mut payload = class.to_be_bytes().to_vec();
    payload.extend_from_slice(&method.to_be_bytes());
    payload.extend_from_slice(arguments);
    frame(1, channel, &payload)
}

fn long_string(text: &str) -> Vec<u8> {
    let mut out = (text.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(text.as_bytes());
    out
}

fn short_string_at(bytes: &[u8], at: usize) -> (String, usize) {
    let length = bytes[at] as usize;
    (String::from_utf8_lossy(&bytes[at + 1..at + 1 + length]).to_string(), at + 1 + length)
}

fn long_string_at(bytes: &[u8], at: usize) -> (Vec<u8>, usize) {
    let length = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    (bytes[at + 4..at + 4 + length].to_vec(), at + 4 + length)
}

fn read_frame(connection: &mut TcpStream) -> Option<(u8, u16, Vec<u8>)> {
    let mut header = [0_u8; 7];
    connection.read_exact(&mut header).ok()?;
    let mut payload = vec![0_u8; u32::from_be_bytes(header[3..7].try_into().unwrap()) as usize + 1];
    connection.read_exact(&mut payload).ok()?;
    payload.pop();
    Some((header[0], u16::from_be_bytes([header[1], header[2]]), payload))
}

/// A publish in flight: where it goes, how big its body is and what arrived of it.
struct Pending {
    exchange: String,
    routing_key: String,
    header: Vec<u8>,
    size: usize,
    body: Vec<u8>,
}

/// One broker connection: the handshake state and the publish being assembled from its content frames.
struct Session<'a> {
    connection: TcpStream,
    published: &'a Mutex<Vec<Published>>,
    logins: &'a Mutex<Vec<(Vec<u8>, String)>>,
    exchanges: &'a Mutex<Vec<(String, String)>>,
    behaviour: &'a Mutex<Behaviour>,
    response: Vec<u8>,
    pending: Option<Pending>,
    confirms: bool,
    delivery_tags: std::collections::HashMap<u16, u64>,
}

impl Session<'_> {
    /// Reads the protocol header and offers the PLAIN mechanism; false when the client is gone.
    fn handshake(&mut self) -> bool {
        let mut protocol_header = [0_u8; 8];
        if self.connection.read_exact(&mut protocol_header).is_err() {
            return false;
        }
        let mut start = vec![0, 9];
        start.extend_from_slice(&0_u32.to_be_bytes());
        start.extend(long_string("PLAIN"));
        start.extend(long_string("en_US"));
        self.connection.write_all(&method(0, 10, 10, &start)).is_ok()
    }

    fn run(&mut self) {
        if !self.handshake() {
            return;
        }
        while let Some((kind, channel, payload)) = read_frame(&mut self.connection) {
            let Some(answers) = self.handle_frame(kind, channel, &payload) else {
                return;
            };
            if !answers.is_empty() && self.connection.write_all(&answers).is_err() {
                return;
            }
        }
    }

    /// The bytes to answer with, or `None` when the connection is closed.
    fn handle_frame(&mut self, kind: u8, channel: u16, payload: &[u8]) -> Option<Vec<u8>> {
        let mut answers: Vec<u8> = Vec::new();
        match kind {
            1 => self.handle_method(channel, payload, &mut answers)?,
            2 => self.record_content_header(payload),
            3 => self.record_content_body(payload),
            _ => {}
        }
        self.complete_publish(channel, &mut answers);
        Some(answers)
    }

    fn handle_method(&mut self, channel: u16, payload: &[u8], answers: &mut Vec<u8>) -> Option<()> {
        let (class, number) = (u16::from_be_bytes([payload[0], payload[1]]), u16::from_be_bytes([payload[2], payload[3]]));
        let arguments = &payload[4..];
        match class {
            10 => self.handle_connection_method(number, arguments, answers)?,
            _ => self.handle_channel_method(channel, (class, number), arguments, answers),
        }
        Some(())
    }

    fn handle_connection_method(&mut self, number: u16, arguments: &[u8], answers: &mut Vec<u8>) -> Option<()> {
        match number {
            11 => self.start_ok(arguments, answers),
            40 => {
                self.logins.lock().push((self.response.clone(), short_string_at(arguments, 0).0));
                answers.extend(method(0, 10, 41, &[0]));
            }
            50 => {
                let _ = self.connection.write_all(&method(0, 10, 51, &[]));
                return None;
            }
            _ => {}
        }
        Some(())
    }

    /// StartOk: client properties (table), mechanism, response, locale.
    fn start_ok(&mut self, arguments: &[u8], answers: &mut Vec<u8>) {
        let (_, at) = long_string_at(arguments, 0);
        let (_, at) = short_string_at(arguments, at);
        self.response = long_string_at(arguments, at).0;
        let mut tune = 2047_u16.to_be_bytes().to_vec();
        tune.extend_from_slice(&131_072_u32.to_be_bytes());
        tune.extend_from_slice(&0_u16.to_be_bytes());
        answers.extend(method(0, 10, 30, &tune));
    }

    fn handle_channel_method(&mut self, channel: u16, key: (u16, u16), arguments: &[u8], answers: &mut Vec<u8>) {
        match key {
            (20, 10) if self.behaviour.lock().refuse_channels => answers.extend(close_connection()),
            (20, 10) => answers.extend(method(channel, 20, 11, &long_string(""))),
            (20, 40) => answers.extend(method(channel, 20, 41, &[])),
            (40, 10) => self.declare_exchange(channel, arguments, answers),
            (85, 10) if self.behaviour.lock().refuse_confirms => answers.extend(close_channel(channel, (85, 10))),
            (85, 10) => {
                self.confirms = true;
                answers.extend(method(channel, 85, 11, &[]));
            }
            (60, 40) => self.begin_publish(arguments),
            _ => {}
        }
    }

    fn declare_exchange(&mut self, channel: u16, arguments: &[u8], answers: &mut Vec<u8>) {
        let (name, at) = short_string_at(arguments, 2);
        let (kind_name, at) = short_string_at(arguments, at);
        let no_wait = arguments[at] & 0x10 != 0;
        self.exchanges.lock().push((name, kind_name));
        if self.behaviour.lock().refuse_exchange {
            answers.extend(close_channel(channel, (40, 10)));
        } else if !no_wait {
            answers.extend(method(channel, 40, 11, &[]));
        }
    }

    fn begin_publish(&mut self, arguments: &[u8]) {
        let (exchange, at) = short_string_at(arguments, 2);
        let (routing_key, _) = short_string_at(arguments, at);
        self.pending = Some(Pending { exchange, routing_key, header: Vec::new(), size: 0, body: Vec::new() });
    }

    fn record_content_header(&mut self, payload: &[u8]) {
        if let Some(current) = self.pending.as_mut() {
            current.size = u64::from_be_bytes(payload[4..12].try_into().unwrap()) as usize;
            current.header = payload.to_vec();
        }
    }

    fn record_content_body(&mut self, payload: &[u8]) {
        if let Some(current) = self.pending.as_mut() {
            current.body.extend_from_slice(payload);
        }
    }

    /// Records the publish once its header and all of its body arrived and answers it when confirms are on.
    fn complete_publish(&mut self, channel: u16, answers: &mut Vec<u8>) {
        let complete = self.pending.as_ref().is_some_and(|current| !current.header.is_empty() && current.body.len() >= current.size);
        if !complete {
            return;
        }
        let done = self.pending.take().unwrap();
        self.published.lock().push(Published { exchange: done.exchange, routing_key: done.routing_key, body: done.body, header: done.header });
        if self.confirms {
            answers.extend(self.confirmation(channel));
        }
    }

    /// The basic.ack (or basic.nack) for the next delivery tag of the channel.
    fn confirmation(&mut self, channel: u16) -> Vec<u8> {
        let tag = self.delivery_tags.entry(channel).or_insert(0);
        *tag += 1;
        let mut confirmation = tag.to_be_bytes().to_vec();
        confirmation.push(0);
        let number = if self.behaviour.lock().nack { 120 } else { 80 };
        method(channel, 60, number, &confirmation)
    }
}

/// channel.close with a precondition failure for the method (class, method) of the client.
fn close_channel(channel: u16, refused: (u16, u16)) -> Vec<u8> {
    let mut close = 406_u16.to_be_bytes().to_vec();
    close.extend_from_slice(&[17]);
    close.extend_from_slice(b"PRECONDITION_FAIL");
    close.extend_from_slice(&refused.0.to_be_bytes());
    close.extend_from_slice(&refused.1.to_be_bytes());
    method(channel, 20, 40, &close)
}

/// connection.close with a resource error, as a broker that has no channel to give.
fn close_connection() -> Vec<u8> {
    let mut close = 506_u16.to_be_bytes().to_vec();
    close.extend_from_slice(&[14]);
    close.extend_from_slice(b"RESOURCE_ERROR");
    close.extend_from_slice(&20_u16.to_be_bytes());
    close.extend_from_slice(&10_u16.to_be_bytes());
    method(0, 10, 50, &close)
}

fn serve(connection: TcpStream, published: &Mutex<Vec<Published>>, logins: &Mutex<Vec<(Vec<u8>, String)>>, exchanges: &Mutex<Vec<(String, String)>>, behaviour: &Mutex<Behaviour>) {
    let mut session = Session { connection, published, logins, exchanges, behaviour, response: Vec::new(), pending: None, confirms: false, delivery_tags: std::collections::HashMap::new() };
    session.run();
}

fn quiet() -> s3lite_logger::internal::logger::LogOnce {
    Arc::new(|_ctx, _err, _id, _kind| {})
}

fn args_for(address: &str) -> AMQPArgs {
    AMQPArgs { enable: true, url: format!("amqp://{address}/"), exchange: "events".to_string(), routing_key: "key".to_string(), exchange_type: "direct".to_string(), delivery_mode: 2, ..Default::default() }
}

fn target_for(address: &str, tweak: impl FnOnce(&mut AMQPArgs)) -> Arc<AMQPTarget> {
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
fn stored_with_url(url: serde_json::Value) -> AMQPArgs {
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

fn recording_logger() -> (s3lite_logger::internal::logger::LogOnce, Arc<Mutex<Vec<String>>>) {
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
