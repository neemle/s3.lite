//! PORT OF go-src/internal/event/target/nsq.go (288 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;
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

pub const NSQ_ADDRESS: &str = "nsqd_address";
pub const NSQ_TOPIC: &str = "topic";
pub const NSQTLS: &str = "tls";
pub const NSQTLS_SKIP_VERIFY: &str = "tls_skip_verify";
pub const NSQ_QUEUE_DIR: &str = "queue_dir";
pub const NSQ_QUEUE_LIMIT: &str = "queue_limit";

pub const ENV_NSQ_ENABLE: &str = "S3LITE_NOTIFY_NSQ_ENABLE";
pub const ENV_NSQ_ADDRESS: &str = "S3LITE_NOTIFY_NSQ_NSQD_ADDRESS";
pub const ENV_NSQ_TOPIC: &str = "S3LITE_NOTIFY_NSQ_TOPIC";
pub const ENV_NSQTLS: &str = "S3LITE_NOTIFY_NSQ_TLS";
pub const ENV_NSQTLS_SKIP_VERIFY: &str = "S3LITE_NOTIFY_NSQ_TLS_SKIP_VERIFY";
pub const ENV_NSQ_QUEUE_DIR: &str = "S3LITE_NOTIFY_NSQ_QUEUE_DIR";
pub const ENV_NSQ_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_NSQ_QUEUE_LIMIT";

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
        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        Ok(())
    }
}

// nsq.Config (the part used here)
#[derive(Clone, Default)]
pub struct NSQConfig {
    pub tls_v1: bool,
    pub tls_config_insecure_skip_verify: bool, // TlsConfig: &tls.Config{InsecureSkipVerify: ...}
}

// nsq.Producer
// TODO(port): github.com/nsqio/go-nsq has no Rust client; a minimal TCP (V2 protocol) producer is
// implemented here (PUB / NOP). TLS upgrade (IDENTIFY tls_v1) is not implemented.
#[cfg(feature = "nsq")]
pub struct NSQProducer {
    pub addr: String,
    pub config: NSQConfig,
    pub conn: std::sync::Mutex<Option<std::net::TcpStream>>,
}

#[cfg(feature = "nsq")]
impl NSQProducer {
    // nsq.NewProducer(addr, config)
    pub fn new_producer(address: &str, config: &NSQConfig) -> Result<NSQProducer> {
        Ok(NSQProducer { addr: address.to_string(), config: config.clone(), conn: std::sync::Mutex::new(None) })
    }

    fn connect(&self, slot: &mut Option<std::net::TcpStream>) -> Result<()> {
        if slot.is_some() {
            return Ok(());
        }
        let mut stream = std::net::TcpStream::connect(&self.addr)?;
        stream.set_read_timeout(Some(Duration::from_mins(1)))?;
        stream.set_write_timeout(Some(Duration::from_secs(1)))?;
        stream.write_all(b"  V2")?;
        *slot = Some(stream);
        Ok(())
    }

    // Ping causes the Producer to connect to it's configured nsqd (if not already
    // connected) and send a `Nop` command, returning any error that might occur.
    pub fn ping(&self) -> Result<()> {
        let mut connection = self.conn.lock().unwrap();
        self.connect(&mut connection)?;
        let result = connection.as_mut().unwrap().write_all(b"NOP\n");
        if let Err(error) = result {
            *connection = None;
            return Err(error.into());
        }
        Ok(())
    }

    // Publish synchronously publishes a message body to the specified topic, returning
    // an error if publish failed
    pub fn publish(&self, topic: &str, body: &[u8]) -> Result<()> {
        let mut connection = self.conn.lock().unwrap();
        self.connect(&mut connection)?;
        let result = (|| -> std::io::Result<Result<()>> {
            let stream = connection.as_mut().unwrap();
            let mut buffer: Vec<u8> = Vec::new();
            buffer.extend_from_slice(format!("PUB {topic}\n").as_bytes());
            buffer.extend_from_slice(&(body.len() as u32).to_be_bytes());
            buffer.extend_from_slice(body);
            stream.write_all(&buffer)?;
            // response frame: size(4) frameType(4) data
            let mut hdr = [0u8; 8];
            stream.read_exact(&mut hdr)?;
            let size = u32::from_be_bytes(hdr[0..4].try_into().unwrap()) as usize;
            let frame_type = u32::from_be_bytes(hdr[4..8].try_into().unwrap());
            // the frame size is the server's claim: bounded, and the buffer grows only as bytes arrive
            if size > MAX_RESPONSE_FRAME {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "nsq: response frame too large"));
            }
            let data = s3lite_rt::bounded::read_exact_vec(stream, size.saturating_sub(4))?;
            if frame_type == 1 {
                return Ok(Err(anyhow!("E_{}", String::from_utf8_lossy(&data))));
            }
            Ok(Ok(()))
        })();
        match result {
            Ok(res) => res,
            Err(error) => {
                *connection = None;
                Err(error.into())
            }
        }
    }

    // Stop initiates a graceful stop of the Producer (permanent)
    pub fn stop(&self) {
        *self.conn.lock().unwrap() = None;
    }
}

// NSQTarget - NSQ target.
#[cfg(feature = "nsq")]
pub struct NSQTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: NSQArgs,
    pub producer: std::sync::Mutex<Option<Arc<NSQProducer>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub config: std::sync::Mutex<Option<NSQConfig>>,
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
        self.init()?;
        self.check_active()
    }

    pub fn check_active(&self) -> Result<bool> {
        let mut pg = self.producer.lock().unwrap();
        if pg.is_none() {
            let config = self.config.lock().unwrap().clone().unwrap_or_default();
            let producer = NSQProducer::new_producer(&self.args.nsqd_address.string(), &config)?;
            *pg = Some(Arc::new(producer));
        }
        let producer = pg.clone().unwrap();
        drop(pg);

        if let Err(error) = producer.ping() {
            // To treat "connection refused" errors as errNotConnected.
            if xnet::is_conn_refused_err(&error) {
                return Err(store::StoreError::NotConnected.into());
            }
            return Err(error);
        }
        Ok(true)
    }

    // Save - saves the events to the store which will be replayed when the nsq connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            state.put(event_data)?;
            return Ok(());
        }

        self.init()?;

        self.check_active()?;
        self.send(event_data)
    }

    // send - sends an event to the NSQ.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let object_name = crate::pkg::url::query_unescape(&event_data.s3.object.key)?;
        let key = event_data.s3.bucket.name.clone() + "/" + &object_name;

        let data = serde_json::to_vec(&event::Log { event_name: event_data.event_name, key: key, records: vec![event_data] })?;

        let producer = self.producer.lock().unwrap().clone().unwrap();
        producer.publish(&self.args.topic, &data)
    }

    // SendFromStore - reads an event from store and sends it to NSQ.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()?;

        self.check_active()?;

        let event_data = match self.store.as_ref().unwrap().get_value(&key) {
            Ok(value) => value,
            Err(e_err) => {
                // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
                // Such events will not exist and wouldve been already been sent successfully.
                if crate::pkg::os::is_not_exist(&e_err) {
                    return Ok(());
                }
                return Err(e_err);
            }
        };

        self.send(event_data)?;

        // Delete the event from store.
        self.store.as_ref().unwrap().delete_key(&key)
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

    pub fn init_nsq(&self) -> Result<()> {
        let args = &self.args;

        let mut config = NSQConfig::default(); // nsq.NewConfig()
        if args.tls.enable {
            config.tls_v1 = true;
            config.tls_config_insecure_skip_verify = args.tls.skip_verify;
        }
        *self.config.lock().unwrap() = Some(config.clone());

        let producer = match NSQProducer::new_producer(&args.nsqd_address.string(), &config) {
            Ok(value) => Arc::new(value),
            Err(error) => {
                (self.logger_once)(&Ctx::background(), Some(&error), &self.id().string(), &[]);
                return Err(error);
            }
        };
        *self.producer.lock().unwrap() = Some(producer.clone());

        if let Err(error) = producer.ping() {
            // To treat "connection refused" errors as errNotConnected.
            if !xnet::is_conn_refused_err(&error) && !xnet::is_conn_reset_err(&error) {
                (self.logger_once)(&Ctx::background(), Some(&error), &self.id().string(), &[]);
            }
            producer.stop();
            return Err(error);
        }

        let yes = self.check_active()?;
        if !yes {
            return Err(store::StoreError::NotConnected.into());
        }

        Ok(())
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
        config: std::sync::Mutex::new(None),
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
