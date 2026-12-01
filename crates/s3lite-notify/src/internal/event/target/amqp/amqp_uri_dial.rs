use s3lite_logger::internal::store::Store;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::Deserialize;
use std::sync::Arc;
use crate::internal::{event, logger, store};
use std::path::Path;
use std::str::FromStr;
use crate::internal::event::target::amqp::AmqpURI;
use crate::internal::event::target::amqp::amqp_uri_obj::AmqpUriObj;
#[cfg(feature = "amqp")]
use crate::internal::event::target::amqp::AmqpConnection;
use crate::internal::event::target::amqp::AMQPArgs;
#[cfg(feature = "amqp")]
use crate::internal::event::target::amqp::AMQPTarget;

#[cfg(all(test, feature = "amqp"))]
#[path = "amqp_uri_tests.rs"]
mod tests;

/// de_amqp_uri reads the "url" field of a legacy config.json. Go marshals an amqp091.URI as an object (Scheme, Host, Port,
/// Username, Password, Vhost, ...); the port keeps the URI in its string form (URI.String()), which is also accepted here.
pub(crate) fn de_amqp_uri<'de, D: serde::Deserializer<'de>>(de: D) -> std::result::Result<AmqpURI, D::Error> {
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
fn amqp_dial_uri(url: &str) -> Result<lapin::uri::AMQPUri> {
    let parsed = url::Url::parse(url).map_err(|error| anyhow!("invalid AMQP endpoint: {error}"))?;
    let mut uri = lapin::uri::AMQPUri::from_str(url).map_err(|error| anyhow!("invalid AMQP endpoint: {error}"))?;
    // The client URI parser uses Url::domain and substitutes localhost for an IPv6 literal.
    if let Some(url::Host::Ipv6(address)) = parsed.host() {
        uri.authority.host = address.to_string();
    }
    if uri.vhost.is_empty() {
        uri.vhost = "/".to_string();
    }
    Ok(uri)
}

// err == amqp091.ErrClosed: the connection is not usable any more. lapin reports a connection that the broker dropped as
// `invalid connection state: Error`, one that was closed as `... Closed`.
#[cfg(feature = "amqp")]
pub(super) fn is_amqp_closed_err(err: &Error) -> bool {
    err.downcast_ref::<lapin::Error>().is_some_and(|error| matches!(error.kind(), lapin::ErrorKind::InvalidConnectionState(_)))
}

// Opens a connection to the broker.
#[cfg(feature = "amqp")]
pub(super) fn dial_amqp(url: &str) -> Result<AmqpConnection> {
    dial_amqp_with(url, |address| {
        Ok(amqp_block(lapin::Connection::connect_uri(address, lapin::ConnectionProperties::default()))?)
    })
}

#[cfg(feature = "amqp")]
fn dial_amqp_with<T>(url: &str, connect: impl FnOnce(lapin::uri::AMQPUri) -> Result<T>) -> Result<T> {
    connect(amqp_dial_uri(url)?)
}

// lapin is async; Go code is blocking. Bridge with block_on.
#[cfg(feature = "amqp")]
pub(super) fn amqp_block<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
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
        dial: Box::new(dial_amqp),
        logger_once,
        store: queue_store,
        quit_ch,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

/// Without the `amqp` feature there is no AMQP client to parse the URL with: accept what the client would at least
/// need, an `amqp://` or `amqps://` URL with a host.
#[cfg(not(feature = "amqp"))]
pub(super) fn validate_amqp_url_without_client(raw: &str) -> Result<()> {
    let u = url::Url::parse(raw).map_err(|e| anyhow!("{}", e))?;
    if u.scheme() != "amqp" && u.scheme() != "amqps" {
        return Err(anyhow!("AMQP scheme must be amqp or amqps"));
    }
    if u.host_str().unwrap_or("").is_empty() {
        return Err(anyhow!("AMQP URL has no host"));
    }
    Ok(())
}

#[cfg(all(test, feature = "amqp"))]
#[path = "amqp_endpoint_tests.rs"]
mod endpoint_tests;
