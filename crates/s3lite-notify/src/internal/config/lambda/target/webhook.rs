//! PORT OF go-src/internal/config/lambda/target/webhook.go (246 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use std::sync::atomic::{AtomicI64, Ordering};

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use crate::internal::config::lambda::event;
use crate::internal::http as xhttp;
use crate::internal::logger;
// TODO(port): pkg crate mapping (certs / net) assumed at crate::pkg
use crate::pkg::certs;
use crate::pkg::net as xnet;

// Webhook constants
pub const WebhookEndpoint: &str = "endpoint";
pub const WebhookAuthToken: &str = "auth_token";
pub const WebhookClientCert: &str = "client_cert";
pub const WebhookClientKey: &str = "client_key";

pub const EnvWebhookEnable: &str = "S3LITE_LAMBDA_WEBHOOK_ENABLE";
pub const EnvWebhookEndpoint: &str = "S3LITE_LAMBDA_WEBHOOK_ENDPOINT";
pub const EnvWebhookAuthToken: &str = "S3LITE_LAMBDA_WEBHOOK_AUTH_TOKEN";
pub const EnvWebhookClientCert: &str = "S3LITE_LAMBDA_WEBHOOK_CLIENT_CERT";
pub const EnvWebhookClientKey: &str = "S3LITE_LAMBDA_WEBHOOK_CLIENT_KEY";

// WebhookArgs - Webhook target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct WebhookArgs {
    #[serde(rename = "enable")]
    pub Enable: bool,
    #[serde(rename = "endpoint")]
    pub Endpoint: xnet::URL,
    #[serde(rename = "authToken")]
    pub AuthToken: String,
    // *http.Transport -> reqwest::Client
    #[serde(skip)]
    pub Transport: Option<reqwest::Client>,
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
        if self.ClientCert != "" && self.ClientKey == "" || self.ClientCert == "" && self.ClientKey != "" {
            return Err(anyhow!("cert and key must be specified as a pair"));
        }
        Ok(())
    }
}

// WebhookTarget - Webhook target.
pub struct WebhookTarget {
    pub activeRequests: AtomicI64,
    pub totalRequests: AtomicI64,
    pub failedRequests: AtomicI64,

    pub lazyInit: lazyInit,

    pub id: event::TargetID,
    pub args: WebhookArgs,
    pub transport: Option<reqwest::Client>,
    pub httpClient: parking_lot::RwLock<Option<reqwest::Client>>,
    pub loggerOnce: logger::LogOnce,
    pub cancel: CancellationToken,
    pub cancelCh: CancellationToken,
}

// errNotConnected - indicates that the target connection is not active.
pub fn errNotConnected() -> Error {
    anyhow!("not connected to target server/service")
}

impl WebhookTarget {
    // ID - returns target ID.
    pub fn ID(&self) -> event::TargetID {
        self.id.clone()
    }

    // IsActive - Return true if target is up and active
    pub async fn IsActive(&self) -> Result<bool> {
        if let Err(err) = self.init().await {
            return Err(err);
        }
        self.isActive().await
    }

    pub async fn isActive(&self) -> Result<bool> {
        let client = self.httpClient.read().clone().unwrap_or_default();
        let mut req = client
            .head(self.args.Endpoint.String())
            .timeout(Duration::from_secs(5));
        let tokens: Vec<&str> = self.args.AuthToken.split_whitespace().collect();
        match tokens.len() {
            2 => {
                req = req.header("Authorization", self.args.AuthToken.clone());
            }
            1 => {
                req = req.header("Authorization", format!("Bearer {}", self.args.AuthToken));
            }
            _ => {}
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(err) => {
                let err: Error = err.into();
                if xnet::IsNetworkOrHostDown(&err, true) {
                    return Err(errNotConnected());
                }
                return Err(err);
            }
        };
        let _ = resp.bytes().await; // drain body
        // No network failure i.e response from the target means its up
        Ok(true)
    }

    // Stat - returns lambda webhook target statistics such as
    // current calls in progress, successfully completed functions
    // failed functions.
    pub fn Stat(&self) -> event::TargetStat {
        event::TargetStat {
            ID: self.id.clone(),
            ActiveRequests: self.activeRequests.load(Ordering::SeqCst),
            TotalRequests: self.totalRequests.load(Ordering::SeqCst),
            FailedRequests: self.failedRequests.load(Ordering::SeqCst),
        }
    }

    // Send - sends an event to the webhook.
    pub async fn Send(&self, eventData: event::Event) -> Result<reqwest::Response> {
        self.activeRequests.fetch_add(1, Ordering::SeqCst);
        // defer atomic.AddInt64(&target.activeRequests, -1)

        self.totalRequests.fetch_add(1, Ordering::SeqCst);

        let res = self.send_inner(eventData).await;
        // defer func() { if err != nil { failedRequests++ } }()
        if res.is_err() {
            self.failedRequests.fetch_add(1, Ordering::SeqCst);
        }
        self.activeRequests.fetch_add(-1, Ordering::SeqCst);
        res
    }

    async fn send_inner(&self, eventData: event::Event) -> Result<reqwest::Response> {
        self.init().await?;

        let data = serde_json::to_vec(&eventData)?;

        let client = self.httpClient.read().clone().unwrap_or_default();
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
                req = req.header("Authorization", format!("Bearer {}", self.args.AuthToken));
            }
            _ => {}
        }

        req = req.header("Content-Type", "application/json");

        Ok(req.send().await?)
    }

    // Close the target. Will cancel all active requests.
    pub fn Close(&self) -> Result<()> {
        self.cancel.cancel();
        Ok(())
    }

    pub async fn init(&self) -> Result<()> {
        self.lazyInit.Do(|| self.initWebhook()).await
    }

    // Only called from init()
    pub async fn initWebhook(&self) -> Result<()> {
        let args = &self.args;
        let mut transport = self.transport.clone();

        if args.ClientCert != "" && args.ClientKey != "" {
            // TODO(port): certs.NewManager + ReloadOnSignal(SIGHUP) + GetClientCertificate hot-reload;
            // here we just load the pair once into a reqwest identity.
            let mut pem = tokio::fs::read(&args.ClientCert).await?;
            pem.extend_from_slice(b"\n");
            pem.extend(tokio::fs::read(&args.ClientKey).await?);
            let identity = reqwest::Identity::from_pem(&pem)?;
            transport = Some(reqwest::Client::builder().identity(identity).build()?);
        }
        *self.httpClient.write() = transport;

        let yes = self.isActive().await?;
        if !yes {
            return Err(errNotConnected());
        }

        Ok(())
    }
}

#[async_trait]
impl event::Target for WebhookTarget {
    fn ID(&self) -> event::TargetID {
        WebhookTarget::ID(self)
    }
    async fn IsActive(&self) -> Result<bool> {
        WebhookTarget::IsActive(self).await
    }
    async fn Send(&self, e: event::Event) -> Result<reqwest::Response> {
        WebhookTarget::Send(self, e).await
    }
    fn Stat(&self) -> event::TargetStat {
        WebhookTarget::Stat(self)
    }
    async fn Close(&self) -> Result<()> {
        WebhookTarget::Close(self)
    }
}

// NewWebhookTarget - creates new Webhook target.
pub fn NewWebhookTarget(
    ctx: &CancellationToken,
    id: &str,
    args: WebhookArgs,
    loggerOnce: logger::LogOnce,
    transport: Option<reqwest::Client>,
) -> Result<WebhookTarget> {
    let cancel = ctx.child_token();

    let target = WebhookTarget {
        activeRequests: AtomicI64::new(0),
        totalRequests: AtomicI64::new(0),
        failedRequests: AtomicI64::new(0),
        lazyInit: lazyInit::default(),
        id: event::TargetID {
            ID: id.to_string(),
            Name: "webhook".to_string(),
        },
        args,
        loggerOnce,
        transport,
        httpClient: parking_lot::RwLock::new(None),
        cancelCh: cancel.clone(),
        cancel,
    };

    Ok(target)
}
