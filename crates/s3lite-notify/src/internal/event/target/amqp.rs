//! PORT OF go-src/internal/event/target/amqp.go (376 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;
use crate::internal::event;
use crate::internal::logger;
use crate::internal::once;
use crate::internal::store;
use std::path::Path;
use std::str::FromStr;
use crate::pkg::net as xnet; // xnet "pkg/net"

// github.com/rabbitmq/amqp091-go -> `lapin` crate
// TODO(port): amqp091.URI -> kept as its string form (URI.String())
pub type AmqpURI = String;

/// The Go JSON form of an amqp091.URI (Scheme, Host, Port, Username, Password, Vhost, ...).
#[derive(serde::Deserialize, Default)]
#[serde(default)]
struct AmqpUriObj {
    #[serde(rename = "Scheme")]
    scheme: String,
    #[serde(rename = "Host")]
    host: String,
    #[serde(rename = "Port")]
    port: i64,
    #[serde(rename = "Username")]
    username: String,
    #[serde(rename = "Password")]
    password: String,
    #[serde(rename = "Vhost")]
    vhost: String,
}

/// de_amqp_uri reads the "url" field of a legacy config.json. Go marshals an amqp091.URI as an object (Scheme, Host, Port,
/// Username, Password, Vhost, ...); the port keeps the URI in its string form (URI.String()), which is also accepted here.
fn de_amqp_uri<'de, D: serde::Deserializer<'de>>(de: D) -> std::result::Result<AmqpURI, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Repr {
        Str(String),
        Obj(AmqpUriObj),
    }
    Ok(match Repr::deserialize(de)? {
        Repr::Str(s) => s,
        Repr::Obj(o) => amqpURIString(&o),
    })
}

/// amqpURIString is amqp091.URI.String(): guest/guest and the default port of the scheme are left out, the default
/// vhost "/" is the path "/".
fn amqpURIString(o: &AmqpUriObj) -> String {
    let AmqpUriObj { scheme, host, port, username, password, vhost } = o;
    let port = *port;
    if scheme.is_empty() && host.is_empty() {
        return String::new(); // the zero URI of a target that was never configured
    }
    let Ok(mut u) = url::Url::parse(&format!("{scheme}://{host}")) else {
        return String::new();
    };
    if username != "guest" || password != "guest" {
        let _ = u.set_username(username);
        if password != "guest" {
            let _ = u.set_password(Some(password));
        }
    }
    let default_port = match scheme.as_str() {
        "amqp" => Some(5672),
        "amqps" => Some(5671),
        _ => None,
    };
    if default_port != Some(port) && port > 0 && port <= u16::MAX as i64 {
        let _ = u.set_port(Some(port as u16));
    }
    u.set_path(if vhost == "/" || vhost.is_empty() { "/" } else { vhost });
    u.to_string()
}
/// amqpDialURI - amqp091.Dial parses the URL with ParseURI: an empty path is the default vhost "/" (lapin keeps it empty,
/// which the broker rejects as `vhost  not found`).
#[cfg(feature = "amqp")]
fn amqpDialURI(url: &str) -> lapin::uri::AMQPUri {
    let mut u = lapin::uri::AMQPUri::from_str(url).unwrap_or_default();
    if u.vhost.is_empty() {
        u.vhost = "/".to_string();
    }
    u
}

#[cfg(feature = "amqp")]
pub type AmqpConnection = lapin::Connection;
#[cfg(feature = "amqp")]
pub type AmqpChannel = lapin::Channel;

// err == amqp091.ErrClosed || net.OpError "use of closed network connection"
#[cfg(feature = "amqp")]
fn isAMQPClosedErr(err: &Error) -> bool {
    let s = err.to_string();
    s.contains("closed") || s.contains("use of closed network connection")
}

// Opens a connection to the broker.
#[cfg(feature = "amqp")]
fn dialAMQP(url: &str) -> Result<AmqpConnection> {
    Ok(amqpBlock(lapin::Connection::connect_uri(amqpDialURI(url), lapin::ConnectionProperties::default()))?)
}

// lapin is async; Go code is blocking. Bridge with block_on.
#[cfg(feature = "amqp")]
fn amqpBlock<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

// AMQPArgs - AMQP target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct AMQPArgs {
    #[serde(rename = "enable")]
    pub Enable: bool,
    #[serde(rename = "url", deserialize_with = "de_amqp_uri")]
    pub URL: AmqpURI,
    #[serde(rename = "exchange")]
    pub Exchange: String,
    #[serde(rename = "routingKey")]
    pub RoutingKey: String,
    #[serde(rename = "exchangeType")]
    pub ExchangeType: String,
    #[serde(rename = "deliveryMode")]
    pub DeliveryMode: u8,
    #[serde(rename = "mandatory")]
    pub Mandatory: bool,
    #[serde(rename = "immediate")]
    pub Immediate: bool,
    #[serde(rename = "durable")]
    pub Durable: bool,
    #[serde(rename = "internal")]
    pub Internal: bool,
    #[serde(rename = "noWait")]
    pub NoWait: bool,
    #[serde(rename = "autoDeleted")]
    pub AutoDeleted: bool,
    #[serde(rename = "publisherConfirms")]
    pub PublisherConfirms: bool,
    #[serde(rename = "queueDir")]
    pub QueueDir: String,
    #[serde(rename = "queueLimit")]
    pub QueueLimit: u64,
}

// AMQP input constants.
//
// ST1003 We cannot change these exported names.
//
//nolint:staticcheck
pub const AmqpQueueDir: &str = "queue_dir";
pub const AmqpQueueLimit: &str = "queue_limit";

pub const AmqpURL: &str = "url";
pub const AmqpExchange: &str = "exchange";
pub const AmqpRoutingKey: &str = "routing_key";
pub const AmqpExchangeType: &str = "exchange_type";
pub const AmqpDeliveryMode: &str = "delivery_mode";
pub const AmqpMandatory: &str = "mandatory";
pub const AmqpImmediate: &str = "immediate";
pub const AmqpDurable: &str = "durable";
pub const AmqpInternal: &str = "internal";
pub const AmqpNoWait: &str = "no_wait";
pub const AmqpAutoDeleted: &str = "auto_deleted";
pub const AmqpArguments: &str = "arguments";
pub const AmqpPublisherConfirms: &str = "publisher_confirms";

pub const EnvAMQPEnable: &str = "S3LITE_NOTIFY_AMQP_ENABLE";
pub const EnvAMQPURL: &str = "S3LITE_NOTIFY_AMQP_URL";
pub const EnvAMQPExchange: &str = "S3LITE_NOTIFY_AMQP_EXCHANGE";
pub const EnvAMQPRoutingKey: &str = "S3LITE_NOTIFY_AMQP_ROUTING_KEY";
pub const EnvAMQPExchangeType: &str = "S3LITE_NOTIFY_AMQP_EXCHANGE_TYPE";
pub const EnvAMQPDeliveryMode: &str = "S3LITE_NOTIFY_AMQP_DELIVERY_MODE";
pub const EnvAMQPMandatory: &str = "S3LITE_NOTIFY_AMQP_MANDATORY";
pub const EnvAMQPImmediate: &str = "S3LITE_NOTIFY_AMQP_IMMEDIATE";
pub const EnvAMQPDurable: &str = "S3LITE_NOTIFY_AMQP_DURABLE";
pub const EnvAMQPInternal: &str = "S3LITE_NOTIFY_AMQP_INTERNAL";
pub const EnvAMQPNoWait: &str = "S3LITE_NOTIFY_AMQP_NO_WAIT";
pub const EnvAMQPAutoDeleted: &str = "S3LITE_NOTIFY_AMQP_AUTO_DELETED";
pub const EnvAMQPArguments: &str = "S3LITE_NOTIFY_AMQP_ARGUMENTS";
pub const EnvAMQPPublisherConfirms: &str = "S3LITE_NOTIFY_AMQP_PUBLISHING_CONFIRMS";
pub const EnvAMQPQueueDir: &str = "S3LITE_NOTIFY_AMQP_QUEUE_DIR";
pub const EnvAMQPQueueLimit: &str = "S3LITE_NOTIFY_AMQP_QUEUE_LIMIT";

impl AMQPArgs {
    // Validate AMQP arguments
    pub fn Validate(&self) -> Result<()> {
        if !self.Enable {
            return Ok(());
        }
        // amqp091.ParseURI(a.URL.String())
        #[cfg(feature = "amqp")]
        lapin::uri::AMQPUri::from_str(&self.URL).map_err(|e| anyhow!("{e}"))?;
        #[cfg(not(feature = "amqp"))]
        validateAmqpURLWithoutClient(&self.URL)?;
        if self.QueueDir != ""
            && !Path::new(&self.QueueDir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        Ok(())
    }
}

// AMQPTarget - AMQP target
#[cfg(feature = "amqp")]
pub struct AMQPTarget {
    pub initOnce: once::Init,

    pub id: event::TargetID,
    pub args: AMQPArgs,
    // conn + connMutex sync.Mutex
    pub conn: std::sync::Mutex<Option<AmqpConnection>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub loggerOnce: logger::LogOnce,

    pub quitCh: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "amqp")]
impl AMQPTarget {
    // ID - returns TargetID.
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
        let (ch, _) = self.channel()?;
        // defer ch.Close()
        let _ = amqpBlock(ch.close(200, "OK".into()));
        Ok(true)
    }

    // TODO(port): Go returns `chan amqp091.Confirmation` as the second value; lapin returns confirmations
    // from basic_publish, so a bool ("confirms enabled") is returned instead.
    pub fn channel(&self) -> Result<(AmqpChannel, bool)> {
        let mut connGuard = self.conn.lock().unwrap(); // connMutex.Lock(); defer Unlock()

        if let Some(conn) = connGuard.as_ref()
            && let Some(opened) = self.channelOnOpenConn(conn)?
        {
            return Ok(opened);
        }

        let conn = match dialAMQP(&self.args.URL) {
            Ok(c) => c,
            Err(err) if xnet::IsConnRefusedErr(&err) => return Err(store::StoreError::NotConnected.into()),
            Err(err) => return Err(err),
        };

        let ch = amqpBlock(conn.create_channel())?;

        *connGuard = Some(conn);

        self.withPublisherConfirms(ch)
    }

    // A channel of the already open connection; None when that connection turned out to be closed
    // (it is closed for good then, and the caller dials a new one).
    fn channelOnOpenConn(&self, conn: &AmqpConnection) -> Result<Option<(AmqpChannel, bool)>> {
        match amqpBlock(conn.create_channel()) {
            Ok(ch) => Ok(Some(self.withPublisherConfirms(ch)?)),
            Err(err) => {
                let err: Error = err.into();
                if !isAMQPClosedErr(&err) {
                    return Err(err);
                }

                // close when we know this is a network error.
                let _ = amqpBlock(conn.close(200, "OK".into()));
                Ok(None)
            }
        }
    }

    // Switches the channel to publisher confirms when they are enabled.
    fn withPublisherConfirms(&self, ch: AmqpChannel) -> Result<(AmqpChannel, bool)> {
        if !self.args.PublisherConfirms {
            return Ok((ch, false));
        }
        // confirms := ch.NotifyPublish(make(chan amqp091.Confirmation, 1))
        if let Err(err) = amqpBlock(ch.confirm_select(lapin::options::ConfirmSelectOptions::default())) {
            let _ = amqpBlock(ch.close(200, "OK".into()));
            return Err(err.into());
        }
        Ok((ch, true))
    }

    // send - sends an event to the AMQP091.
    pub fn send(&self, eventData: event::Event, ch: &AmqpChannel, confirms: bool) -> Result<()> {
        let objectName = crate::pkg::url::QueryUnescape(&eventData.S3.Object.Key)?;
        let key = eventData.S3.Bucket.Name.clone() + "/" + &objectName;

        let data = serde_json::to_vec(&event::Log { EventName: eventData.EventName, Key: key, Records: vec![eventData.clone()] })?;

        self.declareExchange(ch)?;

        let confirm = amqpBlock(ch.basic_publish(
            self.args.Exchange.as_str().into(),
            self.args.RoutingKey.as_str().into(),
            lapin::options::BasicPublishOptions { mandatory: self.args.Mandatory, immediate: self.args.Immediate },
            &data,
            self.publishProperties(&eventData),
        ))?;

        // check for publisher confirms only if its enabled
        if self.args.PublisherConfirms {
            let confirmed = amqpBlock(confirm)?;
            if !confirmed.is_ack() {
                // TODO(port): amqp091.Confirmation.DeliveryTag has no direct lapin equivalent
                return Err(anyhow!("failed delivery of delivery tag: {}", 0));
            }
        }

        Ok(())
    }

    fn declareExchange(&self, ch: &AmqpChannel) -> Result<()> {
        amqpBlock(ch.exchange_declare(
            self.args.Exchange.as_str().into(),
            lapin::ExchangeKind::Custom(self.args.ExchangeType.clone()),
            lapin::options::ExchangeDeclareOptions {
                passive: false,
                durable: self.args.Durable,
                auto_delete: self.args.AutoDeleted,
                internal: self.args.Internal,
                nowait: self.args.NoWait,
            },
            lapin::types::FieldTable::default(),
        ))?;
        Ok(())
    }

    fn publishProperties(&self, eventData: &event::Event) -> lapin::BasicProperties {
        let mut headers = lapin::types::FieldTable::default(); // amqp091.Table
        // Add more information here as required, but be aware to not overload headers
        headers.insert("minio-bucket".into(), lapin::types::AMQPValue::LongString(eventData.S3.Bucket.Name.clone().into()));
        headers.insert("minio-event".into(), lapin::types::AMQPValue::LongString(eventData.EventName.String().into()));
        lapin::BasicProperties::default()
            .with_headers(headers)
            .with_content_type("application/json".into())
            .with_delivery_mode(self.args.DeliveryMode)
    }

    // Save - saves the events to the store which will be replayed when the amqp connection is active.
    pub fn Save(&self, eventData: event::Event) -> Result<()> {
        if let Some(st) = &self.store {
            st.Put(eventData)?;
            return Ok(());
        }
        self.init()?;
        let (ch, confirms) = self.channel()?;
        // defer ch.Close()
        let r = self.send(eventData, &ch, confirms);
        let _ = amqpBlock(ch.close(200, "OK".into()));
        r
    }

    // SendFromStore - reads an event from store and sends it to AMQP091.
    pub fn SendFromStore(&self, key: store::Key) -> Result<()> {
        self.init()?;

        let (ch, confirms) = self.channel()?;
        // defer ch.Close()
        let r = self.sendStored(&key, &ch, confirms);
        let _ = amqpBlock(ch.close(200, "OK".into()));
        r
    }

    fn sendStored(&self, key: &store::Key, ch: &AmqpChannel, confirms: bool) -> Result<()> {
        let queue = self.store.as_ref().unwrap();
        let eventData = match queue.Get(key) {
            Ok(v) => v,
            // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
            // Such events will not exist and wouldve been already been sent successfully.
            Err(eErr) if crate::pkg::os::IsNotExist(&eErr) => return Ok(()),
            Err(eErr) => return Err(eErr),
        };

        self.send(eventData, ch, confirms)?;

        // Delete the event from store.
        queue.Del(key)
    }

    // Close - does nothing and available for interface compatibility.
    pub fn Close(&self) -> Result<()> {
        let _ = self.quitCh.cancel(); // close(target.quitCh)
        if let Some(conn) = self.conn.lock().unwrap().as_ref() {
            return amqpBlock(conn.close(200, "OK".into())).map_err(std::convert::Into::into);
        }
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.initOnce.Do(|| self.initAMQP())
    }

    pub fn initAMQP(&self) -> Result<()> {
        let conn = match dialAMQP(&self.args.URL) {
            Ok(c) => c,
            Err(err) => {
                if xnet::IsConnRefusedErr(&err) || xnet::IsConnResetErr(&err) {
                    (self.loggerOnce)(&Ctx::background(), Some(&err), &self.ID().String(), &[]);
                }
                return Err(err);
            }
        };
        *self.conn.lock().unwrap() = Some(conn);

        Ok(())
    }
}

// NewAMQPTarget - creates new AMQP target.
#[cfg(feature = "amqp")]
pub fn NewAMQPTarget(id: &str, args: AMQPArgs, loggerOnce: logger::LogOnce) -> Result<Arc<AMQPTarget>> {
    let mut queueStore: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.QueueDir != "" {
        let queueDir = Path::new(&args.QueueDir).join(format!("{}{}{}", storePrefix, "-amqp-", id));
        let qs = store::NewQueueStore::<event::Event>(&queueDir.to_string_lossy(), args.QueueLimit, event::StoreExtension);
        if let Err(err) = qs.Open() {
            return Err(anyhow!("unable to initialize the queue store of AMQP `{id}`: {err}"));
        }
        queueStore = Some(Arc::new(qs));
    }

    let quitCh = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(AMQPTarget {
        initOnce: Default::default(),
        id: event::TargetID { ID: id.to_string(), Name: "amqp".to_string() },
        args,
        conn: std::sync::Mutex::new(None),
        loggerOnce,
        store: queueStore,
        quitCh,
    });

    if target.store.is_some() {
        store::StreamItems(target.store.clone().unwrap(), target.clone(), target.quitCh.clone(), target.loggerOnce.clone());
    }

    Ok(target)
}

#[cfg(feature = "amqp")]
impl store::Target for AMQPTarget {
    fn Name(&self) -> String {
        AMQPTarget::Name(self)
    }
    fn SendFromStore(&self, key: store::Key) -> Result<()> {
        AMQPTarget::SendFromStore(self, key)
    }
}

/// Without the `amqp` feature there is no AMQP client to parse the URL with: accept what the client would at least
/// need, an `amqp://` or `amqps://` URL with a host.
#[cfg(not(feature = "amqp"))]
fn validateAmqpURLWithoutClient(raw: &str) -> Result<()> {
    let u = url::Url::parse(raw).map_err(|e| anyhow!("{}", e))?;
    if u.scheme() != "amqp" && u.scheme() != "amqps" {
        return Err(anyhow!("AMQP scheme must be amqp or amqps"));
    }
    if u.host_str().unwrap_or("").is_empty() {
        return Err(anyhow!("AMQP URL has no host"));
    }
    Ok(())
}
