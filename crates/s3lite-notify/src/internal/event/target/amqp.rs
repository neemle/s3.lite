//! PORT OF go-src/internal/event/target/amqp.go (376 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, is_offline_error, not_connected_if_refused};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::event;
use crate::internal::logger;
use crate::internal::once;
use crate::internal::store;
use std::path::Path;
use std::str::FromStr;

// github.com/rabbitmq/amqp091-go -> `lapin` crate
// TODO(port): amqp091.URI -> kept as its string form (URI.String())
pub(crate) type AmqpURI = String;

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
        Repr::Str(text) => text,
        Repr::Obj(object) => amqp_uri_string(&object),
    })
}

/// amqpURIString is amqp091.URI.String(): guest/guest and the default port of the scheme are left out, the default
/// vhost "/" is the path "/".
fn amqp_uri_string(object: &AmqpUriObj) -> String {
    let AmqpUriObj { scheme, host, port, username, password, vhost } = object;
    let port = *port;
    if scheme.is_empty() && host.is_empty() {
        return String::new(); // the zero URI of a target that was never configured
    }
    let Ok(mut url) = url::Url::parse(&format!("{scheme}://{host}")) else {
        return String::new();
    };
    if username != "guest" || password != "guest" {
        let _ = url.set_username(username);
        if password != "guest" {
            let _ = url.set_password(Some(password));
        }
    }
    let default_port = match scheme.as_str() {
        "amqp" => Some(5672),
        "amqps" => Some(5671),
        _ => None,
    };
    if default_port != Some(port) && port > 0 && port <= u16::MAX as i64 {
        let _ = url.set_port(Some(port as u16));
    }
    url.set_path(if vhost == "/" || vhost.is_empty() { "/" } else { vhost });
    url.to_string()
}
/// amqpDialURI - amqp091.Dial parses the URL with ParseURI: an empty path is the default vhost "/" (lapin keeps it empty,
/// which the broker rejects as `vhost  not found`).
#[cfg(feature = "amqp")]
fn amqp_dial_uri(url: &str) -> lapin::uri::AMQPUri {
    let mut uri = lapin::uri::AMQPUri::from_str(url).unwrap_or_default();
    if uri.vhost.is_empty() {
        uri.vhost = "/".to_string();
    }
    uri
}

#[cfg(feature = "amqp")]
pub(crate) type AmqpConnection = lapin::Connection;
#[cfg(feature = "amqp")]
pub(crate) type AmqpChannel = lapin::Channel;

// err == amqp091.ErrClosed: the connection is not usable any more. lapin reports a connection that the broker dropped as
// `invalid connection state: Error`, one that was closed as `... Closed`.
#[cfg(feature = "amqp")]
fn is_amqp_closed_err(err: &Error) -> bool {
    err.downcast_ref::<lapin::Error>().is_some_and(|error| matches!(error.kind(), lapin::ErrorKind::InvalidConnectionState(_)))
}

// Opens a connection to the broker.
#[cfg(feature = "amqp")]
fn dial_amqp(url: &str) -> Result<AmqpConnection> {
    Ok(amqp_block(lapin::Connection::connect_uri(amqp_dial_uri(url), lapin::ConnectionProperties::default()))?)
}

// lapin is async; Go code is blocking. Bridge with block_on.
#[cfg(feature = "amqp")]
fn amqp_block<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

// AMQPArgs - AMQP target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct AMQPArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "url", deserialize_with = "de_amqp_uri")]
    pub url: AmqpURI,
    #[serde(rename = "exchange")]
    pub exchange: String,
    #[serde(rename = "routingKey")]
    pub routing_key: String,
    #[serde(rename = "exchangeType")]
    pub exchange_type: String,
    #[serde(rename = "deliveryMode")]
    pub delivery_mode: u8,
    #[serde(rename = "mandatory")]
    pub mandatory: bool,
    #[serde(rename = "immediate")]
    pub immediate: bool,
    #[serde(rename = "durable")]
    pub durable: bool,
    #[serde(rename = "internal")]
    pub internal: bool,
    #[serde(rename = "noWait")]
    pub no_wait: bool,
    #[serde(rename = "autoDeleted")]
    pub auto_deleted: bool,
    #[serde(rename = "publisherConfirms")]
    pub publisher_confirms: bool,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
}

// AMQP input constants.
//
// ST1003 We cannot change these exported names.
//
//nolint:staticcheck
pub(crate) const AMQP_QUEUE_DIR: &str = "queue_dir";
pub(crate) const AMQP_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const AMQP_URL: &str = "url";
pub(crate) const AMQP_EXCHANGE: &str = "exchange";
pub(crate) const AMQP_ROUTING_KEY: &str = "routing_key";
pub(crate) const AMQP_EXCHANGE_TYPE: &str = "exchange_type";
pub(crate) const AMQP_DELIVERY_MODE: &str = "delivery_mode";
pub(crate) const AMQP_MANDATORY: &str = "mandatory";
pub(crate) const AMQP_IMMEDIATE: &str = "immediate";
pub(crate) const AMQP_DURABLE: &str = "durable";
pub(crate) const AMQP_INTERNAL: &str = "internal";
pub(crate) const AMQP_NO_WAIT: &str = "no_wait";
pub(crate) const AMQP_AUTO_DELETED: &str = "auto_deleted";
pub(crate) const AMQP_PUBLISHER_CONFIRMS: &str = "publisher_confirms";

pub(crate) const ENV_AMQP_ENABLE: &str = "S3LITE_NOTIFY_AMQP_ENABLE";
pub(crate) const ENV_AMQPURL: &str = "S3LITE_NOTIFY_AMQP_URL";
pub(crate) const ENV_AMQP_EXCHANGE: &str = "S3LITE_NOTIFY_AMQP_EXCHANGE";
pub(crate) const ENV_AMQP_ROUTING_KEY: &str = "S3LITE_NOTIFY_AMQP_ROUTING_KEY";
pub(crate) const ENV_AMQP_EXCHANGE_TYPE: &str = "S3LITE_NOTIFY_AMQP_EXCHANGE_TYPE";
pub(crate) const ENV_AMQP_DELIVERY_MODE: &str = "S3LITE_NOTIFY_AMQP_DELIVERY_MODE";
pub(crate) const ENV_AMQP_MANDATORY: &str = "S3LITE_NOTIFY_AMQP_MANDATORY";
pub(crate) const ENV_AMQP_IMMEDIATE: &str = "S3LITE_NOTIFY_AMQP_IMMEDIATE";
pub(crate) const ENV_AMQP_DURABLE: &str = "S3LITE_NOTIFY_AMQP_DURABLE";
pub(crate) const ENV_AMQP_INTERNAL: &str = "S3LITE_NOTIFY_AMQP_INTERNAL";
pub(crate) const ENV_AMQP_NO_WAIT: &str = "S3LITE_NOTIFY_AMQP_NO_WAIT";
pub(crate) const ENV_AMQP_AUTO_DELETED: &str = "S3LITE_NOTIFY_AMQP_AUTO_DELETED";
pub(crate) const ENV_AMQP_PUBLISHER_CONFIRMS: &str = "S3LITE_NOTIFY_AMQP_PUBLISHING_CONFIRMS";
pub(crate) const ENV_AMQP_QUEUE_DIR: &str = "S3LITE_NOTIFY_AMQP_QUEUE_DIR";
pub(crate) const ENV_AMQP_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_AMQP_QUEUE_LIMIT";

impl AMQPArgs {
    // Validate AMQP arguments
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        // amqp091.ParseURI(a.URL.String())
        #[cfg(feature = "amqp")]
        lapin::uri::AMQPUri::from_str(&self.url).map_err(|error| anyhow!("{error}"))?;
        #[cfg(not(feature = "amqp"))]
        validate_amqp_url_without_client(&self.url)?;
        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }

        Ok(())
    }
}

// AMQPTarget - AMQP target
#[cfg(feature = "amqp")]
pub struct AMQPTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: AMQPArgs,
    // conn + connMutex sync.Mutex
    pub conn: std::sync::Mutex<Option<AmqpConnection>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,

    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "amqp")]
impl AMQPTarget {
    // ID - returns TargetID.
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
        // defer ch.Close()
        self.channel().map(|(ch, _)| {
            let _ = amqp_block(ch.close(200, "OK".into()));
        })
    }

    // TODO(port): Go returns `chan amqp091.Confirmation` as the second value; lapin returns confirmations
    // from basic_publish, so a bool ("confirms enabled") is returned instead.
    pub(crate) fn channel(&self) -> Result<(AmqpChannel, bool)> {
        let mut conn_guard = self.conn.lock().unwrap(); // connMutex.Lock(); defer Unlock()

        conn_guard
            .as_ref()
            .map_or(Ok(None), |connection| self.channel_on_open_conn(connection))
            .and_then(|opened| opened.map_or_else(|| self.channel_on_new_conn(&mut conn_guard), Ok))
    }

    // A channel of a newly dialed connection, which is kept for the next channels.
    fn channel_on_new_conn(&self, slot: &mut Option<AmqpConnection>) -> Result<(AmqpChannel, bool)> {
        dial_amqp(&self.args.url)
            .map_err(not_connected_if_refused)
            .and_then(|connection| {
                amqp_block(connection.create_channel()).map_err(Error::from).map(|ch| {
                    *slot = Some(connection);
                    ch
                })
            })
            .and_then(|ch| self.with_publisher_confirms(ch))
    }

    // A channel of the already open connection; None when that connection turned out to be closed
    // (it is closed for good then, and the caller dials a new one).
    fn channel_on_open_conn(&self, connection: &AmqpConnection) -> Result<Option<(AmqpChannel, bool)>> {
        match amqp_block(connection.create_channel()) {
            Ok(ch) => self.with_publisher_confirms(ch).map(Some),
            Err(err) => {
                let err: Error = err.into();
                if !is_amqp_closed_err(&err) {
                    return Err(err);
                }

                // close when we know this is a network error.
                let _ = amqp_block(connection.close(200, "OK".into()));
                Ok(None)
            }
        }
    }

    // Switches the channel to publisher confirms when they are enabled.
    fn with_publisher_confirms(&self, ch: AmqpChannel) -> Result<(AmqpChannel, bool)> {
        if !self.args.publisher_confirms {
            return Ok((ch, false));
        }
        // confirms := ch.NotifyPublish(make(chan amqp091.Confirmation, 1))
        match amqp_block(ch.confirm_select(lapin::options::ConfirmSelectOptions::default())) {
            Ok(()) => Ok((ch, true)),
            Err(error) => {
                let _ = amqp_block(ch.close(200, "OK".into()));
                Err(error.into())
            }
        }
    }

    // send - sends an event to the AMQP091.
    pub fn send(&self, event_data: event::Event, ch: &AmqpChannel, _confirms: bool) -> Result<()> {
        log_message(event_data.clone()).and_then(|(_, data)| {
            self.declare_exchange(ch)
                .and_then(|()| {
                    amqp_block(ch.basic_publish(
                        self.args.exchange.as_str().into(),
                        self.args.routing_key.as_str().into(),
                        lapin::options::BasicPublishOptions { mandatory: self.args.mandatory, immediate: self.args.immediate },
                        &data,
                        self.publish_properties(&event_data),
                    ))
                    .map_err(Error::from)
                })
                .and_then(|confirm| {
                    // check for publisher confirms only if its enabled
                    if !self.args.publisher_confirms {
                        return Ok(());
                    }
                    amqp_block(confirm).map_err(Error::from).and_then(|confirmed| {
                        // TODO(port): amqp091.Confirmation.DeliveryTag has no direct lapin equivalent
                        if confirmed.is_ack() { Ok(()) } else { Err(anyhow!("failed delivery of delivery tag: {}", 0)) }
                    })
                })
        })
    }

    fn declare_exchange(&self, ch: &AmqpChannel) -> Result<()> {
        amqp_block(ch.exchange_declare(
            self.args.exchange.as_str().into(),
            lapin::ExchangeKind::Custom(self.args.exchange_type.clone()),
            lapin::options::ExchangeDeclareOptions {
                passive: false,
                durable: self.args.durable,
                auto_delete: self.args.auto_deleted,
                internal: self.args.internal,
                nowait: self.args.no_wait,
            },
            lapin::types::FieldTable::default(),
        ))
        .map_err(Error::from)
    }

    fn publish_properties(&self, event_data: &event::Event) -> lapin::BasicProperties {
        let mut headers = lapin::types::FieldTable::default(); // amqp091.Table
        // Add more information here as required, but be aware to not overload headers
        headers.insert("minio-bucket".into(), lapin::types::AMQPValue::LongString(event_data.s3.bucket.name.clone().into()));
        headers.insert("minio-event".into(), lapin::types::AMQPValue::LongString(event_data.event_name.string().into()));
        lapin::BasicProperties::default()
            .with_headers(headers)
            .with_content_type("application/json".into())
            .with_delivery_mode(self.args.delivery_mode)
    }

    // Save - saves the events to the store which will be replayed when the amqp connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.channel()).and_then(|(ch, confirms)| {
            let result = self.send(event_data, &ch, confirms);
            // defer ch.Close()
            let _ = amqp_block(ch.close(200, "OK".into()));
            result
        })
    }

    // SendFromStore - reads an event from store and sends it to AMQP091.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| self.channel()).and_then(|(ch, confirms)| {
            let result = deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data, &ch, confirms));
            // defer ch.Close()
            let _ = amqp_block(ch.close(200, "OK".into()));
            result
        })
    }

    // Close - does nothing and available for interface compatibility.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        if let Some(connection) = self.conn.lock().unwrap().as_ref() {
            return amqp_block(connection.close(200, "OK".into())).map_err(std::convert::Into::into);
        }
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_amqp())
    }

    pub(crate) fn init_amqp(&self) -> Result<()> {
        dial_amqp(&self.args.url)
            .inspect_err(|error| {
                if is_offline_error(error) {
                    (self.logger_once)(&Ctx::background(), Some(error), &self.id().string(), &[]);
                }
            })
            .map(|connection| *self.conn.lock().unwrap() = Some(connection))
    }
}

// NewAMQPTarget - creates new AMQP target.
#[cfg(feature = "amqp")]
pub fn new_amqp_target(id: &str, args: AMQPArgs, logger_once: logger::LogOnce) -> Result<Arc<AMQPTarget>> {
    let mut queue_store: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.queue_dir != "" {
        let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-amqp-", id));
        let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
        if let Err(error) = qs.open() {
            return Err(anyhow!("unable to initialize the queue store of AMQP `{id}`: {error}"));
        }
        queue_store = Some(Arc::new(qs));
    }

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(AMQPTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "amqp".to_string() },
        args,
        conn: std::sync::Mutex::new(None),
        logger_once,
        store: queue_store,
        quit_ch,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

#[cfg(feature = "amqp")]
impl store::Target for AMQPTarget {
    fn name(&self) -> String {
        AMQPTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        AMQPTarget::send_from_store(self, key)
    }
}

/// Without the `amqp` feature there is no AMQP client to parse the URL with: accept what the client would at least
/// need, an `amqp://` or `amqps://` URL with a host.
#[cfg(not(feature = "amqp"))]
fn validate_amqp_url_without_client(raw: &str) -> Result<()> {
    let u = url::Url::parse(raw).map_err(|e| anyhow!("{}", e))?;
    if u.scheme() != "amqp" && u.scheme() != "amqps" {
        return Err(anyhow!("AMQP scheme must be amqp or amqps"));
    }
    if u.host_str().unwrap_or("").is_empty() {
        return Err(anyhow!("AMQP URL has no host"));
    }
    Ok(())
}
