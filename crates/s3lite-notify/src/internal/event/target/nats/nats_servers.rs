use crate::pkg::net as xnet;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::deliver_stored;
use std::time::Duration;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::nats_conn::NatsConn;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::constants::FLUSH_TIMEOUT;
use crate::internal::event::target::nats::nats_args::NATSArgs;
#[cfg(feature = "nats")]
use crate::internal::event::target::nats::nats_target::NATSTarget;

// xnet "pkg/net"


// github.com/nats-io/nats.go -> `async-nats` crate. NATS Streaming (stan.go) is end-of-life upstream and was cut:
// JetStream is the persistent mode.

// Go blocking calls -> async async-nats; bridge with block_on.
#[cfg(feature = "nats")]
pub(super) fn nats_block<F: std::future::IntoFuture>(f: F) -> F::Output {
    s3lite_rt::block_on(f.into_future())
}

// nats.JetStream

// nats.ErrNoServers.Error(): async-nats reports a server that refuses the connection as the I/O error itself.
pub(super) fn is_nats_err_no_servers(err: &Error) -> bool {
    xnet::is_conn_refused_err(err) || err.to_string().contains("no servers available for connection")
}

#[cfg(feature = "nats")]
pub(super) fn flush_for_close(connection: &NatsConn) {
    let _ = nats_block(tokio::time::timeout(FLUSH_TIMEOUT, connection.flush()));
}

// Keeps a freshly dialed connection in its slot and returns it; a failed dial empties the slot and returns the error.
#[cfg(feature = "nats")]
pub(super) fn store_dialed(slot: &mut Option<NatsConn>, dialed: Result<NatsConn>) -> Result<NatsConn> {
    *slot = dialed.as_ref().ok().cloned();
    dialed
}

// A server that cannot be reached means the target is offline.
#[cfg(feature = "nats")]
pub(super) fn not_connected_if_no_servers(error: Error) -> Error {
    if is_nats_err_no_servers(&error) { store::StoreError::NotConnected.into() } else { error }
}

// NewNATSTarget - creates new NATS target.
#[cfg(feature = "nats")]
pub fn new_nats_target(id: &str, args: NATSArgs, logger_once: logger::LogOnce) -> Result<Arc<NATSTarget>> {
    let mut queue_store: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.queue_dir != "" {
        let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-nats-", id));
        let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
        if let Err(error) = qs.open() {
            return Err(anyhow!("unable to initialize the queue store of NATS `{id}`: {error}"));
        }
        queue_store = Some(Arc::new(qs));
    }

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(NATSTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "nats".to_string() },
        args,
        nats_conn: std::sync::Mutex::new(None),
        jstream: std::sync::Mutex::new(None),
        logger_once,
        store: queue_store,
        quit_ch,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}
