use s3lite_logger::internal::store::Store;
use s3lite_ctx::Ctx;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, not_connected_if_down};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use crate::internal::event::target::webhook::webhook_args::WebhookArgs;
use crate::internal::event::target::webhook::webhook_target::WebhookTarget;

// A client that offers the client certificate of the target to the endpoint. A reqwest::Client cannot be re-configured
// once built, so a client with the same client-certificate resolver (re-read on every handshake, hence picking up reloads)
// replaces the shared transport.
// TODO(port): the shared transport's other settings (proxy, timeouts, custom root CAs) are not carried over.
pub(super) fn client_with_certificate(args: &WebhookArgs) -> Result<reqwest::Client> {
    // certs.NewManager(ctx, cert, key, tls.LoadX509KeyPair); ReloadOnSignal(SIGHUP);
    // transport.TLSClientConfig.GetClientCertificate = manager.GetClientCertificate
    crate::pkg::certs::new_manager(&Ctx::background(), &args.client_cert, &args.client_key, crate::internal::config::load_x509_key_pair).and_then(|manager| {
        manager.reload_on_signal(libc::SIGHUP); // allow reloads upon SIGHUP
        let get_cert: crate::internal::http::GetClientCertificateFunc = Arc::new(move || manager.get_client_certificate());
        let tls_cfg = crate::internal::http::TlsConfig { get_client_certificate: Some(get_cert), ..Default::default() };
        crate::internal::http::new_client_config(&tls_cfg, false).and_then(|cfg| reqwest::Client::builder().use_preconfigured_tls(cfg).build().map_err(Error::from))
    })
}

// NewWebhookTarget - creates new Webhook target.
pub fn new_webhook_target(ctx: tokio_util::sync::CancellationToken, id: &str, args: WebhookArgs, logger_once: logger::LogOnce, transport: Option<Arc<reqwest::Client>>) -> Result<Arc<WebhookTarget>> {
    let ctx = ctx.child_token();
    let cancel = ctx.clone();

    let queue_store = open_webhook_queue_store(id, &args).inspect_err(|_| cancel.cancel())?;
    let address = webhook_addr(&args)?;

    let target = Arc::new(WebhookTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "webhook".to_string() },
        args,
        logger_once,
        transport,
        http_client: parking_lot::RwLock::new(None),
        store: queue_store,
        cancel,
        cancel_ch: ctx,
        addr: address,
    });
    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.cancel_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

// The queue store of the target; None when no queue dir is configured.
fn open_webhook_queue_store(id: &str, args: &WebhookArgs) -> Result<Option<Arc<dyn store::Store<event::Event>>>> {
    if args.queue_dir.is_empty() {
        return Ok(None);
    }
    let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-webhook-", id));
    let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
    if let Err(error) = qs.open() {
        return Err(anyhow!("unable to initialize the queue store of Webhook `{id}`: {error}"));
    }
    Ok(Some(Arc::new(qs)))
}

// The webhook addr with the port number format: the endpoint host, plus the default port of the scheme when it has none.
fn webhook_addr(args: &WebhookArgs) -> Result<String> {
    let mut address = args.endpoint.host.clone();
    // net.SplitHostPort(args.Endpoint.Host) -> "missing port in address"
    let missing_port = crate::pkg::net::split_host_and_port(&args.endpoint.host)
        .err()
        .is_some_and(|error| error.to_string().contains("missing port in address"));
    if missing_port {
        match args.endpoint.scheme.to_lowercase().as_str() {
            "http" => address += ":80",
            "https" => address += ":443",
            _ => return Err(anyhow!("unsupported scheme")),
        }
    }
    Ok(address)
}

// The first of the addresses a host name resolved to that accepts a connection; the error of the last failed one otherwise.
pub(super) fn connect_to_first(addresses: impl Iterator<Item = std::net::SocketAddr>) -> Result<std::net::TcpStream> {
    let mut outcome = Err(anyhow!("no address"));
    for address in addresses {
        outcome = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5)).map_err(Error::from);
        if outcome.is_ok() {
            break;
        }
    }
    outcome
}
