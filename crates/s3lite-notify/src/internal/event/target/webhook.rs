//! PORT OF go-src/internal/event/target/webhook.go (316 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use anyhow::anyhow;
use crate::internal::event::target::outcome;
use crate::internal::event::target::format::log_message;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, not_connected_if_down};
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::event;
use crate::internal::logger;
use crate::internal::once;
use crate::internal::store;
use std::path::Path;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU Affero General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU Affero General Public License for more details.
//
// You should have received a copy of the GNU Affero General Public License
// along with this program.  If not, see <http://www.gnu.org/licenses/>.

// Webhook constants
pub(crate) const WEBHOOK_ENDPOINT: &str = "endpoint";
pub(crate) const WEBHOOK_AUTH_TOKEN: &str = "auth_token";
pub(crate) const WEBHOOK_QUEUE_DIR: &str = "queue_dir";
pub(crate) const WEBHOOK_QUEUE_LIMIT: &str = "queue_limit";
pub(crate) const WEBHOOK_CLIENT_CERT: &str = "client_cert";
pub(crate) const WEBHOOK_CLIENT_KEY: &str = "client_key";

pub const ENV_WEBHOOK_ENABLE: &str = "S3LITE_NOTIFY_WEBHOOK_ENABLE";
pub const ENV_WEBHOOK_ENDPOINT: &str = "S3LITE_NOTIFY_WEBHOOK_ENDPOINT";
pub const ENV_WEBHOOK_AUTH_TOKEN: &str = "S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN";
pub(crate) const ENV_WEBHOOK_QUEUE_DIR: &str = "S3LITE_NOTIFY_WEBHOOK_QUEUE_DIR";
pub(crate) const ENV_WEBHOOK_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_WEBHOOK_QUEUE_LIMIT";
pub(crate) const ENV_WEBHOOK_CLIENT_CERT: &str = "S3LITE_NOTIFY_WEBHOOK_CLIENT_CERT";
pub(crate) const ENV_WEBHOOK_CLIENT_KEY: &str = "S3LITE_NOTIFY_WEBHOOK_CLIENT_KEY";

// WebhookArgs - Webhook target arguments.
// TODO(port): Transport is Go *http.Transport; mapped to reqwest::Client builder-less handle
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WebhookArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "endpoint")]
    pub endpoint: crate::pkg::net::URL,
    #[serde(rename = "authToken")]
    pub auth_token: String,
    #[serde(skip)]
    pub transport: Option<Arc<reqwest::Client>>,
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
    #[serde(rename = "clientCert")]
    pub client_cert: String,
    #[serde(rename = "clientKey")]
    pub client_key: String,
}

impl WebhookArgs {
    // Validate WebhookArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        if self.endpoint.is_blank() {
            return Err(anyhow!("endpoint empty"));
        }
        if self.queue_dir != ""
            && !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
        if self.client_cert != "" && self.client_key == "" || self.client_cert == "" && self.client_key != "" {
            return Err(anyhow!("cert and key must be specified as a pair"));
        }
        Ok(())
    }
}

// WebhookTarget - Webhook target.
pub struct WebhookTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: WebhookArgs,
    pub transport: Option<Arc<reqwest::Client>>,
    pub http_client: parking_lot::RwLock<Option<reqwest::Client>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,
    pub cancel: tokio_util::sync::CancellationToken, // context.CancelFunc
    pub cancel_ch: tokio_util::sync::CancellationToken, // <-chan struct{}

    pub addr: String, // full address ip/dns with a port number, e.g.  x.x.x.x:8080
}

impl WebhookTarget {
    // ID - returns target ID.
    pub fn id(&self) -> event::TargetID {
        self.id.clone()
    }

    // Name - returns the Name of the target.
    pub fn name(&self) -> String {
        self.id().string()
    }

    // IsActive - Return true if target is up and active
    pub fn is_active(&self) -> Result<bool> {
        self.init().and_then(|()| self.check_active()).map(|()| true)
    }

    // Store returns any underlying store if set.
    pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

    pub fn check_active(&self) -> Result<()> {
        use std::net::ToSocketAddrs;
        // defer conn.Close() -> Drop
        self.addr.to_socket_addrs().map_err(Error::from).and_then(connect_to_first).map(|_connection| ()).map_err(not_connected_if_down)
    }

    // Save - saves the events to the store if queuestore is configured,
    // which will be replayed when the webhook connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.send(event_data).map_err(not_connected_if_down))
    }

    // send - sends an event to the webhook.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let (_, data) = log_message(event_data)?;

        // TODO(port): http.NewRequest + httpClient.Do is async in reqwest; using blocking bridge
        let client = self.http_client.read().clone().unwrap();
        let mut request = client.post(self.args.endpoint.string()).body(data);

        // Verify if the authToken already contains
        // <Key> <Token> like format, if this is
        // already present we can blindly use the
        // authToken as is instead of adding 'Bearer'
        let tokens: Vec<&str> = self.args.auth_token.split_whitespace().collect();
        match tokens.len() {
            2 => {
                request = request.header("Authorization", self.args.auth_token.clone());
            }
            1 => {
                request = request.header("Authorization", format!("{}{}", "Bearer ", self.args.auth_token));
            }
            _ => {}
        }

        request = request.header("Content-Type", "application/json");

        s3lite_rt::block_on(request.send()).map_err(Error::from).and_then(|response| {
            let status = response.status();
            let _ = s3lite_rt::block_on(response.bytes());
            self.check_status(status)
        })
    }

    fn check_status(&self, status: reqwest::StatusCode) -> Result<()> {
        if status.is_success() {
            // accepted HTTP status codes.
            return Ok(());
        } else if status == reqwest::StatusCode::FORBIDDEN {
            return Err(anyhow!("{} returned '{}', please check if your auth token is correctly set", self.args.endpoint, status));
        }
        Err(anyhow!("{} returned '{}', please check your endpoint configuration", self.args.endpoint, status))
    }

    // SendFromStore - reads an event from store and sends it to webhook.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init().and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data).map_err(not_connected_if_down)))
    }

    // Close - does nothing and available for interface compatibility.
    pub fn close(&self) -> Result<()> {
        self.cancel.cancel();
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_webhook())
    }

    // Only called from init()
    pub(crate) fn init_webhook(&self) -> Result<()> {
        // http.Client{Transport: transport}
        let shared = self.transport.clone().map(|transport_client| (*transport_client).clone()).unwrap_or_default();
        let client = if self.args.client_cert.is_empty() || self.args.client_key.is_empty() { Ok(shared) } else { client_with_certificate(&self.args) };
        client.and_then(|ready| {
            *self.http_client.write() = Some(ready);
            self.check_active()
        })
    }
}

// A client that offers the client certificate of the target to the endpoint. A reqwest::Client cannot be re-configured
// once built, so a client with the same client-certificate resolver (re-read on every handshake, hence picking up reloads)
// replaces the shared transport.
// TODO(port): the shared transport's other settings (proxy, timeouts, custom root CAs) are not carried over.
fn client_with_certificate(args: &WebhookArgs) -> Result<reqwest::Client> {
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

impl store::Target for WebhookTarget {
    fn name(&self) -> String {
        WebhookTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        WebhookTarget::send_from_store(self, key)
    }
}

// The first of the addresses a host name resolved to that accepts a connection; the error of the last failed one otherwise.
fn connect_to_first(addresses: impl Iterator<Item = std::net::SocketAddr>) -> Result<std::net::TcpStream> {
    let mut outcome = Err(anyhow!("no address"));
    for address in addresses {
        outcome = std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5)).map_err(Error::from);
        if outcome.is_ok() {
            break;
        }
    }
    outcome
}
