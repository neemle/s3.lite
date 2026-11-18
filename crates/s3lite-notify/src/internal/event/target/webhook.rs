//! PORT OF go-src/internal/event/target/webhook.go (316 lines)
#![warn(unused_must_use)]
use s3lite_ctx::Ctx;
use super::*;
use crate::prelude::*;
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
pub const WEBHOOK_ENDPOINT: &str = "endpoint";
pub const WEBHOOK_AUTH_TOKEN: &str = "auth_token";
pub const WEBHOOK_QUEUE_DIR: &str = "queue_dir";
pub const WEBHOOK_QUEUE_LIMIT: &str = "queue_limit";
pub const WEBHOOK_CLIENT_CERT: &str = "client_cert";
pub const WEBHOOK_CLIENT_KEY: &str = "client_key";

pub const ENV_WEBHOOK_ENABLE: &str = "S3LITE_NOTIFY_WEBHOOK_ENABLE";
pub const ENV_WEBHOOK_ENDPOINT: &str = "S3LITE_NOTIFY_WEBHOOK_ENDPOINT";
pub const ENV_WEBHOOK_AUTH_TOKEN: &str = "S3LITE_NOTIFY_WEBHOOK_AUTH_TOKEN";
pub const ENV_WEBHOOK_QUEUE_DIR: &str = "S3LITE_NOTIFY_WEBHOOK_QUEUE_DIR";
pub const ENV_WEBHOOK_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_WEBHOOK_QUEUE_LIMIT";
pub const ENV_WEBHOOK_CLIENT_CERT: &str = "S3LITE_NOTIFY_WEBHOOK_CLIENT_CERT";
pub const ENV_WEBHOOK_CLIENT_KEY: &str = "S3LITE_NOTIFY_WEBHOOK_CLIENT_KEY";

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
        self.init()?;
        self.check_active()
    }

    // Store returns any underlying store if set.
    pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

    pub fn check_active(&self) -> Result<bool> {
        use std::net::ToSocketAddrs;
        let connection = (|| -> Result<std::net::TcpStream> {
            let address = self.addr.to_socket_addrs()?.next().ok_or_else(|| anyhow!("no address"))?;
            Ok(std::net::TcpStream::connect_timeout(&address, Duration::from_secs(5))?)
        })();
        let _conn = match connection {
            Ok(value) => value,
            Err(error) => {
                if crate::pkg::net::is_network_or_host_down(&error, false) {
                    return Err(store::StoreError::NotConnected.into());
                }
                return Err(error);
            }
        };
        // defer conn.Close() -> Drop
        Ok(true)
    }

    // Save - saves the events to the store if queuestore is configured,
    // which will be replayed when the webhook connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            state.put(event_data)?;
            return Ok(());
        }
        self.init()?;
        let error = self.send(event_data);
        if let Err(error) = &error
            && crate::pkg::net::is_network_or_host_down(error, false) {
                return Err(store::StoreError::NotConnected.into());
            }
        error
    }

    // send - sends an event to the webhook.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let object_name = crate::pkg::url::query_unescape(&event_data.s3.object.key)?;
        let key = format!("{}{}{}", event_data.s3.bucket.name, "/", object_name);

        let data = serde_json::to_vec(&event::Log { event_name: event_data.event_name.clone(), key: key, records: vec![event_data] })?;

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

        let response = s3lite_rt::block_on(request.send())?;
        let status = response.status();
        let status_str = status.to_string();
        let _ = s3lite_rt::block_on(response.bytes());

        if status.as_u16() >= 200 && status.as_u16() <= 299 {
            // accepted HTTP status codes.
            return Ok(());
        } else if status.as_u16() == 403 {
            return Err(anyhow!("{} returned '{}', please check if your auth token is correctly set", self.args.endpoint, status_str));
        }
        Err(anyhow!("{} returned '{}', please check your endpoint configuration", self.args.endpoint, status_str))
    }

    // SendFromStore - reads an event from store and sends it to webhook.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()?;

        let event_data = match self.store.as_ref().unwrap().get_value(&key) {
            Ok(value) => value,
            Err(e_err) => {
                // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
                // Such events will not exist and would've been already been sent successfully.
                if crate::pkg::os::is_not_exist(&e_err) {
                    return Ok(());
                }
                return Err(e_err);
            }
        };

        if let Err(error) = self.send(event_data) {
            if crate::pkg::net::is_network_or_host_down(&error, false) {
                return Err(store::StoreError::NotConnected.into());
            }
            return Err(error);
        }

        // Delete the event from store.
        self.store.as_ref().unwrap().delete_key(&key)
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
    pub fn init_webhook(&self) -> Result<()> {
        let args = self.args.clone();
        let transport = self.transport.clone();

        // http.Client{Transport: transport}
        let mut client = Some(transport.map(|transport_client| (*transport_client).clone()).unwrap_or_default());
        if args.client_cert != "" && args.client_key != "" {
            // certs.NewManager(ctx, cert, key, tls.LoadX509KeyPair); ReloadOnSignal(SIGHUP);
            // transport.TLSClientConfig.GetClientCertificate = manager.GetClientCertificate
            let manager = crate::pkg::certs::new_manager(&Ctx::background(), &args.client_cert, &args.client_key, crate::internal::config::load_x509_key_pair)?;
            manager.reload_on_signal(libc::SIGHUP); // allow reloads upon SIGHUP
            let get_cert: crate::internal::http::GetClientCertificateFunc = {
                let event_manager = manager;
                Arc::new(move || event_manager.get_client_certificate())
            };
            // A reqwest::Client cannot be re-configured once built, so a client with the same client-certificate
            // resolver (re-read on every handshake, hence picking up reloads) replaces the shared transport.
            // TODO(port): the shared transport's other settings (proxy, timeouts, custom root CAs) are not carried over.
            let tls_cfg = crate::internal::http::TlsConfig { get_client_certificate: Some(get_cert), ..Default::default() };
            let cfg = crate::internal::http::new_client_config(&tls_cfg, false)?;
            client = Some(reqwest::Client::builder().use_preconfigured_tls(cfg).build()?);
        }
        *self.http_client.write() = client;

        let yes = self.check_active()?;
        if !yes {
            return Err(store::StoreError::NotConnected.into());
        }

        Ok(())
    }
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
