//! PORT OF go-src/internal/event/target/nsq.go (288 lines)
#![warn(unused_must_use)]
use crate::internal::event::target::outcome;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, log_unless_offline, not_connected_if_refused};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::event;
use crate::internal::logger;
use crate::internal::once;
use crate::internal::store;
use crate::pkg::net as xnet; // xnet "pkg/net"
use std::io::{Read, Write};
use std::path::Path;

// NSQ constants
/// Largest response frame accepted from an nsqd (the answer to a PUB is "OK" or a short error text).
pub const MAX_RESPONSE_FRAME: usize = 16 << 20;

pub(crate) const NSQ_ADDRESS: &str = "nsqd_address";
pub(crate) const NSQ_TOPIC: &str = "topic";
pub(crate) const NSQTLS: &str = "tls";
pub(crate) const NSQTLS_SKIP_VERIFY: &str = "tls_skip_verify";
pub(crate) const NSQ_QUEUE_DIR: &str = "queue_dir";
pub(crate) const NSQ_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const ENV_NSQ_ENABLE: &str = "S3LITE_NOTIFY_NSQ_ENABLE";
pub(crate) const ENV_NSQ_ADDRESS: &str = "S3LITE_NOTIFY_NSQ_NSQD_ADDRESS";
pub(crate) const ENV_NSQ_TOPIC: &str = "S3LITE_NOTIFY_NSQ_TOPIC";
pub(crate) const ENV_NSQTLS: &str = "S3LITE_NOTIFY_NSQ_TLS";
pub(crate) const ENV_NSQTLS_SKIP_VERIFY: &str = "S3LITE_NOTIFY_NSQ_TLS_SKIP_VERIFY";
pub(crate) const ENV_NSQ_QUEUE_DIR: &str = "S3LITE_NOTIFY_NSQ_QUEUE_DIR";
pub(crate) const ENV_NSQ_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_NSQ_QUEUE_LIMIT";

// anonymous struct in Go: TLS struct {...} `json:"tls"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NSQArgsTLS {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "skipVerify")]
    pub skip_verify: bool,
}

// NSQArgs - NSQ target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NSQArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "nsqdAddress")]
    pub nsqd_address: xnet::Host,
    #[serde(rename = "topic")]
    pub topic: String,
    #[serde(rename = "tls")]
    pub tls: NSQArgsTLS,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
}

impl NSQArgs {
    // Validate NSQArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }

        if self.nsqd_address.is_blank() {
            return Err(anyhow!("empty nsqdAddress"));
        }

        if self.topic == "" {
            return Err(anyhow!("empty topic"));
        }
        if self.tls.enable {
            return Err(anyhow!("nsq: TLS to nsqd is not supported, the target speaks plain TCP"));
        }
        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        Ok(())
    }
}

// nsq.Producer
// github.com/nsqio/go-nsq has no Rust client: a minimal TCP (V2 protocol) producer is implemented here (PUB / NOP).
// There is no TLS upgrade (IDENTIFY tls_v1), so `NSQArgs::ensure_valid` refuses `tls`.
#[cfg(feature = "nsq")]
pub struct NSQProducer {
    pub addr: String,
    pub conn: std::sync::Mutex<Option<std::net::TcpStream>>,
}

#[cfg(feature = "nsq")]
impl NSQProducer {
    // nsq.NewProducer(addr, config): the connection is made with the first command
    pub fn new(address: &str) -> NSQProducer {
        NSQProducer { addr: address.to_string(), conn: std::sync::Mutex::new(None) }
    }

    fn connect(&self, slot: &mut Option<std::net::TcpStream>) -> Result<()> {
        if slot.is_some() {
            return Ok(());
        }
        std::net::TcpStream::connect(&self.addr)
            .and_then(|stream| {
                stream
                    .set_read_timeout(Some(Duration::from_mins(1)))
                    .and_then(|()| stream.set_write_timeout(Some(Duration::from_secs(1))))
                    .and_then(|()| (&stream).write_all(b"  V2"))
                    .map(|()| stream)
            })
            .map(|stream| *slot = Some(stream))
            .map_err(Error::from)
    }

    // Ping causes the Producer to connect to it's configured nsqd (if not already
    // connected) and send a `Nop` command, returning any error that might occur.
    pub(crate) fn ping(&self) -> Result<()> {
        let mut connection = self.conn.lock().unwrap();
        self.connect(&mut connection).and_then(|()| {
            connection.as_mut().unwrap().write_all(b"NOP
").map_err(|error| {
                *connection = None;
                error.into()
            })
        })
    }

    // Publish synchronously publishes a message body to the specified topic, returning
    // an error if publish failed
    pub fn publish(&self, topic: &str, body: &[u8]) -> Result<()> {
        let mut connection = self.conn.lock().unwrap();
        self.connect(&mut connection).and_then(|()| {
            let mut buffer: Vec<u8> = Vec::new();
            buffer.extend_from_slice(format!("PUB {topic}
").as_bytes());
            buffer.extend_from_slice(&(body.len() as u32).to_be_bytes());
            buffer.extend_from_slice(body);
            let stream = connection.as_mut().unwrap();
            // a connection that failed in the middle of the exchange is dropped
            let outcome = stream.write_all(&buffer).and_then(|()| read_reply(stream));
            outcome.unwrap_or_else(|error| {
                *connection = None;
                Err(error.into())
            })
        })
    }

    // Stop initiates a graceful stop of the Producer (permanent)
    pub fn stop(&self) {
        *self.conn.lock().unwrap() = None;
    }
}

// The answer to a PUB: a frame of size(4) frameType(4) data. The outer error is the connection failing, the inner one the
// error frame of the server.
#[cfg(feature = "nsq")]
fn read_reply(stream: &mut std::net::TcpStream) -> std::io::Result<Result<()>> {
    let mut header = [0u8; 8];
    stream.read_exact(&mut header).and_then(|()| {
        let size = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let frame_type = u32::from_be_bytes([header[4], header[5], header[6], header[7]]);
        // the frame size is the server's claim: bounded, and the buffer grows only as bytes arrive
        if size > MAX_RESPONSE_FRAME {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "nsq: response frame too large"));
        }
        s3lite_rt::bounded::read_exact_vec(stream, size.saturating_sub(4)).map(|data| if frame_type == 1 { Err(anyhow!("E_{}", String::from_utf8_lossy(&data))) } else { Ok(()) })
    })
}

// NSQTarget - NSQ target.
#[cfg(feature = "nsq")]
pub struct NSQTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: NSQArgs,
    pub producer: std::sync::Mutex<Option<Arc<NSQProducer>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "nsq")]
impl NSQTarget {
    // ID - returns target ID.
    pub fn id(&self) -> event::TargetID {
        self.id.clone()
    }

    // Name - returns the Name of the target.
    pub fn name(&self) -> String {
        self.id().string()
    }

    // Store returns any underlying store if set.
    pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

    // IsActive - Return true if target is up and active
    pub fn is_active(&self) -> Result<bool> {
        self.init().and_then(|()| self.check_active()).map(|()| true)
    }

    pub fn check_active(&self) -> Result<()> {
        let mut pg = self.producer.lock().unwrap();
        let producer = pg.get_or_insert_with(|| Arc::new(NSQProducer::new(&self.args.nsqd_address.string()))).clone();
        drop(pg);

        // To treat "connection refused" errors as errNotConnected.
        producer.ping().map_err(not_connected_if_refused)
    }

    // Save - saves the events to the store which will be replayed when the nsq connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.check_active()).and_then(|()| self.send(event_data))
    }

    // send - sends an event to the NSQ.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let producer = self.producer.lock().unwrap().clone().unwrap();
        log_message(event_data).and_then(|(_, data)| producer.publish(&self.args.topic, &data))
    }

    // SendFromStore - reads an event from store and sends it to NSQ.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| self.check_active()).and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data)))
    }

    // Close - closes underneath connections to NSQD server.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        if let Some(producer) = self.producer.lock().unwrap().as_ref() {
            // this blocks until complete:
            producer.stop();
        }
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_nsq())
    }

    pub(crate) fn init_nsq(&self) -> Result<()> {
        let producer = Arc::new(NSQProducer::new(&self.args.nsqd_address.string()));
        *self.producer.lock().unwrap() = Some(producer.clone());

        producer
            .ping()
            .inspect_err(|error| {
                // To treat "connection refused" errors as errNotConnected.
                log_unless_offline(&self.logger_once, &self.id, error);
                producer.stop();
            })
            .and_then(|()| self.check_active())
    }
}

// NewNSQTarget - creates new NSQ target.
#[cfg(feature = "nsq")]
pub fn new_nsq_target(id: &str, args: NSQArgs, logger_once: logger::LogOnce) -> Result<Arc<NSQTarget>> {
    let mut queue_store: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.queue_dir != "" {
        let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-nsq-", id));
        let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
        if let Err(error) = qs.open() {
            return Err(anyhow!("unable to initialize the queue store of NSQ `{id}`: {error}"));
        }
        queue_store = Some(Arc::new(qs));
    }

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(NSQTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "nsq".to_string() },
        args,
        producer: std::sync::Mutex::new(None),
        logger_once,
        store: queue_store,
        quit_ch,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

#[cfg(feature = "nsq")]
impl store::Target for NSQTarget {
    fn name(&self) -> String {
        NSQTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        NSQTarget::send_from_store(self, key)
    }
}
