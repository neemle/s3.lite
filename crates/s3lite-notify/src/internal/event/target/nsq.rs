//! PORT OF go-src/internal/event/target/nsq.go (288 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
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

pub const NSQAddress: &str = "nsqd_address";
pub const NSQTopic: &str = "topic";
pub const NSQTLS: &str = "tls";
pub const NSQTLSSkipVerify: &str = "tls_skip_verify";
pub const NSQQueueDir: &str = "queue_dir";
pub const NSQQueueLimit: &str = "queue_limit";

pub const EnvNSQEnable: &str = "S3LITE_NOTIFY_NSQ_ENABLE";
pub const EnvNSQAddress: &str = "S3LITE_NOTIFY_NSQ_NSQD_ADDRESS";
pub const EnvNSQTopic: &str = "S3LITE_NOTIFY_NSQ_TOPIC";
pub const EnvNSQTLS: &str = "S3LITE_NOTIFY_NSQ_TLS";
pub const EnvNSQTLSSkipVerify: &str = "S3LITE_NOTIFY_NSQ_TLS_SKIP_VERIFY";
pub const EnvNSQQueueDir: &str = "S3LITE_NOTIFY_NSQ_QUEUE_DIR";
pub const EnvNSQQueueLimit: &str = "S3LITE_NOTIFY_NSQ_QUEUE_LIMIT";

// anonymous struct in Go: TLS struct {...} `json:"tls"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NSQArgsTLS {
    #[serde(rename = "enable")]
    pub Enable: bool,
    #[serde(rename = "skipVerify")]
    pub SkipVerify: bool,
}

// NSQArgs - NSQ target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NSQArgs {
    #[serde(rename = "enable")]
    pub Enable: bool,
    #[serde(rename = "nsqdAddress")]
    pub NSQDAddress: xnet::Host,
    #[serde(rename = "topic")]
    pub Topic: String,
    #[serde(rename = "tls")]
    pub TLS: NSQArgsTLS,
    #[serde(rename = "queueDir")]
    pub QueueDir: String,
    #[serde(rename = "queueLimit")]
    pub QueueLimit: u64,
}

impl NSQArgs {
    // Validate NSQArgs fields
    pub fn Validate(&self) -> Result<()> {
        if !self.Enable {
            return Ok(());
        }

        if self.NSQDAddress.IsEmpty() {
            return Err(anyhow!("empty nsqdAddress"));
        }

        if self.Topic == "" {
            return Err(anyhow!("empty topic"));
        }
        if self.QueueDir != "" {
            if !Path::new(&self.QueueDir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
        }

        Ok(())
    }
}

// nsq.Config (the part used here)
#[derive(Clone, Default)]
pub struct NSQConfig {
    pub TlsV1: bool,
    pub TlsConfig_InsecureSkipVerify: bool, // TlsConfig: &tls.Config{InsecureSkipVerify: ...}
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
    pub fn NewProducer(addr: &str, config: &NSQConfig) -> Result<NSQProducer> {
        Ok(NSQProducer { addr: addr.to_string(), config: config.clone(), conn: std::sync::Mutex::new(None) })
    }

    fn connect(&self, g: &mut Option<std::net::TcpStream>) -> Result<()> {
        if g.is_some() {
            return Ok(());
        }
        let mut c = std::net::TcpStream::connect(&self.addr)?;
        c.set_read_timeout(Some(Duration::from_secs(60)))?;
        c.set_write_timeout(Some(Duration::from_secs(1)))?;
        c.write_all(b"  V2")?;
        *g = Some(c);
        Ok(())
    }

    // Ping causes the Producer to connect to it's configured nsqd (if not already
    // connected) and send a `Nop` command, returning any error that might occur.
    pub fn Ping(&self) -> Result<()> {
        let mut g = self.conn.lock().unwrap();
        self.connect(&mut g)?;
        let r = g.as_mut().unwrap().write_all(b"NOP\n");
        if let Err(e) = r {
            *g = None;
            return Err(e.into());
        }
        Ok(())
    }

    // Publish synchronously publishes a message body to the specified topic, returning
    // an error if publish failed
    pub fn Publish(&self, topic: &str, body: &[u8]) -> Result<()> {
        let mut g = self.conn.lock().unwrap();
        self.connect(&mut g)?;
        let r = (|| -> std::io::Result<Result<()>> {
            let c = g.as_mut().unwrap();
            let mut buf: Vec<u8> = Vec::new();
            buf.extend_from_slice(format!("PUB {}\n", topic).as_bytes());
            buf.extend_from_slice(&(body.len() as u32).to_be_bytes());
            buf.extend_from_slice(body);
            c.write_all(&buf)?;
            // response frame: size(4) frameType(4) data
            let mut hdr = [0u8; 8];
            c.read_exact(&mut hdr)?;
            let size = u32::from_be_bytes(hdr[0..4].try_into().unwrap()) as usize;
            let frameType = u32::from_be_bytes(hdr[4..8].try_into().unwrap());
            // the frame size is the server's claim: bounded, and the buffer grows only as bytes arrive
            if size > MAX_RESPONSE_FRAME {
                return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "nsq: response frame too large"));
            }
            let data = s3lite_rt::bounded::read_exact_vec(c, size.saturating_sub(4))?;
            if frameType == 1 {
                return Ok(Err(anyhow!("E_{}", String::from_utf8_lossy(&data))));
            }
            Ok(Ok(()))
        })();
        match r {
            Ok(res) => res,
            Err(e) => {
                *g = None;
                Err(e.into())
            }
        }
    }

    // Stop initiates a graceful stop of the Producer (permanent)
    pub fn Stop(&self) {
        *self.conn.lock().unwrap() = None;
    }
}

// NSQTarget - NSQ target.
#[cfg(feature = "nsq")]
pub struct NSQTarget {
    pub initOnce: once::Init,

    pub id: event::TargetID,
    pub args: NSQArgs,
    pub producer: std::sync::Mutex<Option<Arc<NSQProducer>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub config: std::sync::Mutex<Option<NSQConfig>>,
    pub loggerOnce: logger::LogOnce,
    pub quitCh: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "nsq")]
impl NSQTarget {
    // ID - returns target ID.
    pub fn ID(&self) -> event::TargetID {
        self.id.clone()
    }

    // Name - returns the Name of the target.
    pub fn Name(&self) -> String {
        self.ID().String()
    }

    // Store returns any underlying store if set.
    pub fn Store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|s| s as &dyn store::Store<event::Event>)
    }

    // IsActive - Return true if target is up and active
    pub fn IsActive(&self) -> Result<bool> {
        self.init()?;
        self.isActive()
    }

    pub fn isActive(&self) -> Result<bool> {
        let mut pg = self.producer.lock().unwrap();
        if pg.is_none() {
            let config = self.config.lock().unwrap().clone().unwrap_or_default();
            let producer = NSQProducer::NewProducer(&self.args.NSQDAddress.String(), &config)?;
            *pg = Some(Arc::new(producer));
        }
        let producer = pg.clone().unwrap();
        drop(pg);

        if let Err(err) = producer.Ping() {
            // To treat "connection refused" errors as errNotConnected.
            if xnet::IsConnRefusedErr(&err) {
                return Err(store::StoreError::NotConnected.into());
            }
            return Err(err);
        }
        Ok(true)
    }

    // Save - saves the events to the store which will be replayed when the nsq connection is active.
    pub fn Save(&self, eventData: event::Event) -> Result<()> {
        if let Some(st) = &self.store {
            st.Put(eventData)?;
            return Ok(());
        }

        self.init()?;

        self.isActive()?;
        self.send(eventData)
    }

    // send - sends an event to the NSQ.
    pub fn send(&self, eventData: event::Event) -> Result<()> {
        let objectName = crate::pkg::url::QueryUnescape(&eventData.S3.Object.Key)?;
        let key = eventData.S3.Bucket.Name.clone() + "/" + &objectName;

        let data = serde_json::to_vec(&event::Log { EventName: eventData.EventName, Key: key, Records: vec![eventData] })?;

        let producer = self.producer.lock().unwrap().clone().unwrap();
        producer.Publish(&self.args.Topic, &data)
    }

    // SendFromStore - reads an event from store and sends it to NSQ.
    pub fn SendFromStore(&self, key: store::Key) -> Result<()> {
        self.init()?;

        self.isActive()?;

        let eventData = match self.store.as_ref().unwrap().Get(&key) {
            Ok(v) => v,
            Err(eErr) => {
                // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
                // Such events will not exist and wouldve been already been sent successfully.
                if crate::pkg::os::IsNotExist(&eErr) {
                    return Ok(());
                }
                return Err(eErr);
            }
        };

        self.send(eventData)?;

        // Delete the event from store.
        self.store.as_ref().unwrap().Del(&key)
    }

    // Close - closes underneath connections to NSQD server.
    pub fn Close(&self) -> Result<()> {
        let _ = self.quitCh.cancel(); // close(target.quitCh)
        if let Some(producer) = self.producer.lock().unwrap().as_ref() {
            // this blocks until complete:
            producer.Stop();
        }
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.initOnce.Do(|| self.initNSQ())
    }

    pub fn initNSQ(&self) -> Result<()> {
        let args = &self.args;

        let mut config = NSQConfig::default(); // nsq.NewConfig()
        if args.TLS.Enable {
            config.TlsV1 = true;
            config.TlsConfig_InsecureSkipVerify = args.TLS.SkipVerify;
        }
        *self.config.lock().unwrap() = Some(config.clone());

        let producer = match NSQProducer::NewProducer(&args.NSQDAddress.String(), &config) {
            Ok(p) => Arc::new(p),
            Err(err) => {
                (self.loggerOnce)(&Ctx::background(), Some(&crate::internal::ioutil::OwnedError(&err)), &self.ID().String(), &[]);
                return Err(err);
            }
        };
        *self.producer.lock().unwrap() = Some(producer.clone());

        if let Err(err) = producer.Ping() {
            // To treat "connection refused" errors as errNotConnected.
            if !xnet::IsConnRefusedErr(&err) && !xnet::IsConnResetErr(&err) {
                (self.loggerOnce)(&Ctx::background(), Some(&crate::internal::ioutil::OwnedError(&err)), &self.ID().String(), &[]);
            }
            producer.Stop();
            return Err(err);
        }

        let yes = self.isActive()?;
        if !yes {
            return Err(store::StoreError::NotConnected.into());
        }

        Ok(())
    }
}

// NewNSQTarget - creates new NSQ target.
#[cfg(feature = "nsq")]
pub fn NewNSQTarget(id: &str, args: NSQArgs, loggerOnce: logger::LogOnce) -> Result<Arc<NSQTarget>> {
    let mut queueStore: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.QueueDir != "" {
        let queueDir = Path::new(&args.QueueDir).join(format!("{}{}{}", storePrefix, "-nsq-", id));
        let qs = store::NewQueueStore::<event::Event>(&queueDir.to_string_lossy(), args.QueueLimit, event::StoreExtension);
        if let Err(err) = qs.Open() {
            return Err(anyhow!("unable to initialize the queue store of NSQ `{}`: {}", id, err));
        }
        queueStore = Some(Arc::new(qs));
    }

    let quitCh = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(NSQTarget {
        initOnce: Default::default(),
        id: event::TargetID { ID: id.to_string(), Name: "nsq".to_string() },
        args,
        producer: std::sync::Mutex::new(None),
        config: std::sync::Mutex::new(None),
        loggerOnce,
        store: queueStore,
        quitCh,
    });

    if target.store.is_some() {
        store::StreamItems(target.store.clone().unwrap(), target.clone(), target.quitCh.clone(), target.loggerOnce.clone());
    }

    Ok(target)
}

#[cfg(feature = "nsq")]
impl store::Target for NSQTarget {
    fn Name(&self) -> String {
        NSQTarget::Name(self)
    }
    fn SendFromStore(&self, key: store::Key) -> Result<()> {
        NSQTarget::SendFromStore(self, key)
    }
}
