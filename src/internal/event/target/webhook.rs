//! PORT OF go-src/internal/event/target/webhook.go (316 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)]
use super::*;
use crate::prelude::*;
use crate::internal::event;
use crate::internal::logger;
use crate::internal::once;
use crate::internal::store;
use std::path::Path;

// Copyright (c) 2015-2023 MinIO, Inc.
//
// This file is part of MinIO Object Storage stack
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
pub const WebhookEndpoint: &str = "endpoint";
pub const WebhookAuthToken: &str = "auth_token";
pub const WebhookQueueDir: &str = "queue_dir";
pub const WebhookQueueLimit: &str = "queue_limit";
pub const WebhookClientCert: &str = "client_cert";
pub const WebhookClientKey: &str = "client_key";

pub const EnvWebhookEnable: &str = "MINIO_NOTIFY_WEBHOOK_ENABLE";
pub const EnvWebhookEndpoint: &str = "MINIO_NOTIFY_WEBHOOK_ENDPOINT";
pub const EnvWebhookAuthToken: &str = "MINIO_NOTIFY_WEBHOOK_AUTH_TOKEN";
pub const EnvWebhookQueueDir: &str = "MINIO_NOTIFY_WEBHOOK_QUEUE_DIR";
pub const EnvWebhookQueueLimit: &str = "MINIO_NOTIFY_WEBHOOK_QUEUE_LIMIT";
pub const EnvWebhookClientCert: &str = "MINIO_NOTIFY_WEBHOOK_CLIENT_CERT";
pub const EnvWebhookClientKey: &str = "MINIO_NOTIFY_WEBHOOK_CLIENT_KEY";

// WebhookArgs - Webhook target arguments.
// TODO(port): Transport is Go *http.Transport; mapped to reqwest::Client builder-less handle
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WebhookArgs {
    #[serde(rename = "enable")]
    pub Enable: bool,
    #[serde(rename = "endpoint")]
    pub Endpoint: crate::pkg::net::URL,
    #[serde(rename = "authToken")]
    pub AuthToken: String,
    #[serde(skip)]
    pub Transport: Option<Arc<reqwest::Client>>,
    #[serde(rename = "queueDir")]
    pub QueueDir: String,
    #[serde(rename = "queueLimit")]
    pub QueueLimit: u64,
    #[serde(rename = "clientCert")]
    pub ClientCert: String,
    #[serde(rename = "clientKey")]
    pub ClientKey: String,
}

impl WebhookArgs {
    // Validate WebhookArgs fields
    pub fn Validate(&self) -> Result<()> {
        if !self.Enable {
            return Ok(());
        }
        if self.Endpoint.IsEmpty() {
            return Err(anyhow!("endpoint empty"));
        }
        if self.QueueDir != "" {
            if !Path::new(&self.QueueDir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
        }
        if self.ClientCert != "" && self.ClientKey == "" || self.ClientCert == "" && self.ClientKey != "" {
            return Err(anyhow!("cert and key must be specified as a pair"));
        }
        Ok(())
    }
}

// WebhookTarget - Webhook target.
pub struct WebhookTarget {
    pub initOnce: once::Init,

    pub id: event::TargetID,
    pub args: WebhookArgs,
    pub transport: Option<Arc<reqwest::Client>>,
    pub httpClient: parking_lot::RwLock<Option<reqwest::Client>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub loggerOnce: logger::LogOnce,
    pub cancel: tokio_util::sync::CancellationToken, // context.CancelFunc
    pub cancelCh: tokio_util::sync::CancellationToken, // <-chan struct{}

    pub addr: String, // full address ip/dns with a port number, e.g.  x.x.x.x:8080
}

impl WebhookTarget {
    // ID - returns target ID.
    pub fn ID(&self) -> event::TargetID {
        self.id.clone()
    }

    // Name - returns the Name of the target.
    pub fn Name(&self) -> String {
        self.ID().String()
    }

    // IsActive - Return true if target is up and active
    pub fn IsActive(&self) -> Result<bool> {
        self.init()?;
        self.isActive()
    }

    // Store returns any underlying store if set.
    pub fn Store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|s| s as &dyn store::Store<event::Event>)
    }

    pub fn isActive(&self) -> Result<bool> {
        use std::net::ToSocketAddrs;
        let conn = (|| -> Result<std::net::TcpStream> {
            let a = self.addr.to_socket_addrs()?.next().ok_or_else(|| anyhow!("no address"))?;
            Ok(std::net::TcpStream::connect_timeout(&a, Duration::from_secs(5))?)
        })();
        let conn = match conn {
            Ok(c) => c,
            Err(err) => {
                if crate::pkg::net::IsNetworkOrHostDown(&err, false) {
                    return Err(store::ErrNotConnected.into());
                }
                return Err(err);
            }
        };
        // defer conn.Close() -> Drop
        Ok(true)
    }

    // Save - saves the events to the store if queuestore is configured,
    // which will be replayed when the webhook connection is active.
    pub fn Save(&self, eventData: event::Event) -> Result<()> {
        if let Some(st) = &self.store {
            st.Put(eventData)?;
            return Ok(());
        }
        self.init()?;
        let err = self.send(eventData);
        if let Err(err) = &err {
            if crate::pkg::net::IsNetworkOrHostDown(err, false) {
                return Err(store::ErrNotConnected.into());
            }
        }
        err
    }

    // send - sends an event to the webhook.
    pub fn send(&self, eventData: event::Event) -> Result<()> {
        let objectName = crate::pkg::url::QueryUnescape(&eventData.S3.Object.Key)?;
        let key = format!("{}{}{}", eventData.S3.Bucket.Name, "/", objectName);

        let data = serde_json::to_vec(&event::Log { EventName: eventData.EventName.clone(), Key: key, Records: vec![eventData.clone()] })?;

        // TODO(port): http.NewRequest + httpClient.Do is async in reqwest; using blocking bridge
        let client = self.httpClient.read().clone().unwrap();
        let mut req = client.post(self.args.Endpoint.String()).body(data);

        // Verify if the authToken already contains
        // <Key> <Token> like format, if this is
        // already present we can blindly use the
        // authToken as is instead of adding 'Bearer'
        let tokens: Vec<&str> = self.args.AuthToken.split_whitespace().collect();
        match tokens.len() {
            2 => {
                req = req.header("Authorization", self.args.AuthToken.clone());
            }
            1 => {
                req = req.header("Authorization", format!("{}{}", "Bearer ", self.args.AuthToken));
            }
            _ => {}
        }

        req = req.header("Content-Type", "application/json");

        let resp = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(req.send()))?;
        let status = resp.status();
        let statusStr = status.to_string();
        let _ = tokio::task::block_in_place(|| tokio::runtime::Handle::current().block_on(resp.bytes()));

        if status.as_u16() >= 200 && status.as_u16() <= 299 {
            // accepted HTTP status codes.
            return Ok(());
        } else if status.as_u16() == 403 {
            return Err(anyhow!("{} returned '{}', please check if your auth token is correctly set", self.args.Endpoint, statusStr));
        }
        Err(anyhow!("{} returned '{}', please check your endpoint configuration", self.args.Endpoint, statusStr))
    }

    // SendFromStore - reads an event from store and sends it to webhook.
    pub fn SendFromStore(&self, key: store::Key) -> Result<()> {
        self.init()?;

        let eventData = match self.store.as_ref().unwrap().Get(&key) {
            Ok(v) => v,
            Err(eErr) => {
                // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
                // Such events will not exist and would've been already been sent successfully.
                if crate::pkg::os::IsNotExist(&eErr) {
                    return Ok(());
                }
                return Err(eErr);
            }
        };

        if let Err(err) = self.send(eventData) {
            if crate::pkg::net::IsNetworkOrHostDown(&err, false) {
                return Err(store::ErrNotConnected.into());
            }
            return Err(err);
        }

        // Delete the event from store.
        self.store.as_ref().unwrap().Del(&key)
    }

    // Close - does nothing and available for interface compatibility.
    pub fn Close(&self) -> Result<()> {
        self.cancel.cancel();
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.initOnce.Do(|| self.initWebhook())
    }

    // Only called from init()
    pub fn initWebhook(&self) -> Result<()> {
        let args = self.args.clone();
        let transport = self.transport.clone();

        // http.Client{Transport: transport}
        let mut client = Some(transport.map(|t| (*t).clone()).unwrap_or_default());
        if args.ClientCert != "" && args.ClientKey != "" {
            // certs.NewManager(ctx, cert, key, tls.LoadX509KeyPair); ReloadOnSignal(SIGHUP);
            // transport.TLSClientConfig.GetClientCertificate = manager.GetClientCertificate
            let manager = crate::pkg::certs::NewManager(&crate::vendor::context::Background(), &args.ClientCert, &args.ClientKey, crate::internal::config::LoadX509KeyPair)?;
            #[cfg(unix)]
            manager.ReloadOnSignal(libc::SIGHUP); // allow reloads upon SIGHUP
            let getCert: crate::internal::http::GetClientCertificateFunc = {
                let m = manager.clone();
                Arc::new(move || m.GetClientCertificate())
            };
            // A reqwest::Client cannot be re-configured once built, so a client with the same client-certificate
            // resolver (re-read on every handshake, hence picking up reloads) replaces the shared transport.
            // TODO(port): the shared transport's other settings (proxy, timeouts, custom root CAs) are not carried over.
            let tlsCfg = crate::internal::http::TlsConfig { GetClientCertificate: Some(getCert), ..Default::default() };
            let cfg = crate::internal::http::NewClientConfig(&tlsCfg, false)?;
            client = Some(reqwest::Client::builder().use_preconfigured_tls(cfg).build()?);
        }
        *self.httpClient.write() = client;

        let yes = self.isActive()?;
        if !yes {
            return Err(store::ErrNotConnected.into());
        }

        Ok(())
    }
}

// NewWebhookTarget - creates new Webhook target.
pub fn NewWebhookTarget(ctx: tokio_util::sync::CancellationToken, id: &str, args: WebhookArgs, loggerOnce: logger::LogOnce, transport: Option<Arc<reqwest::Client>>) -> Result<Arc<WebhookTarget>> {
    let ctx = ctx.child_token();
    let cancel = ctx.clone();

    let mut queueStore: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.QueueDir != "" {
        let queueDir = Path::new(&args.QueueDir).join(format!("{}{}{}", storePrefix, "-webhook-", id));
        let qs = store::NewQueueStore::<event::Event>(&queueDir.to_string_lossy(), args.QueueLimit, event::StoreExtension);
        if let Err(err) = qs.Open() {
            cancel.cancel();
            return Err(anyhow!("unable to initialize the queue store of Webhook `{}`: {}", id, err));
        }
        queueStore = Some(Arc::new(qs));
    }

    let mut target = WebhookTarget {
        initOnce: Default::default(),
        id: event::TargetID { ID: id.to_string(), Name: "webhook".to_string() },
        args: args.clone(),
        loggerOnce,
        transport,
        httpClient: parking_lot::RwLock::new(None),
        store: queueStore,
        cancel,
        cancelCh: ctx.clone(),
        addr: String::new(),
    };

    // Calculate the webhook addr with the port number format
    target.addr = args.Endpoint.Host.clone();
    // net.SplitHostPort(args.Endpoint.Host) -> "missing port in address"
    let missingPort = crate::pkg::net::SplitHostPort(&args.Endpoint.Host)
        .err()
        .map(|e| e.to_string().contains("missing port in address"))
        .unwrap_or(false);
    if missingPort {
        match args.Endpoint.Scheme.to_lowercase().as_str() {
            "http" => {
                target.addr += ":80";
            }
            "https" => {
                target.addr += ":443";
            }
            _ => {
                return Err(anyhow!("unsupported scheme"));
            }
        }
    }

    let target = Arc::new(target);
    if target.store.is_some() {
        store::StreamItems(target.store.clone().unwrap(), target.clone(), target.cancelCh.clone(), target.loggerOnce.clone());
    }

    Ok(target)
}

impl store::Target for WebhookTarget {
    fn Name(&self) -> String {
        WebhookTarget::Name(self)
    }
    fn SendFromStore(&self, key: store::Key) -> Result<()> {
        WebhookTarget::SendFromStore(self, key)
    }
}
