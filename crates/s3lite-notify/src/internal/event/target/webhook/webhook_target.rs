use crate::internal::event::target::format::log_message;
use crate::internal::event::target::outcome::{deliver_stored, not_connected_if_down};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::webhook::WebhookArgs;
use crate::internal::event::target::webhook::client_webhook::{client_with_certificate, connect_to_first};

#[cfg(test)]
#[path = "webhook_target_tests.rs"]
mod tests;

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
        self.require_open()?;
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
        let request = self.build_request(event_data)?;
        s3lite_rt::block_on(request.send()).map_err(Error::from).and_then(|response| {
            let status = response.status();
            let _ = s3lite_rt::block_on(response.bytes());
            self.check_status(status)
        })
    }

    fn build_request(&self, event_data: event::Event) -> Result<reqwest::RequestBuilder> {
        let (_, data) = log_message(event_data)?;
        let client = {
            let slot = self.http_client.read();
            self.require_open()?;
            slot.clone().ok_or(store::StoreError::NotConnected)?
        };

        let mut request = client.post(self.args.endpoint.string()).body(data);

        // Verify if the authToken already contains
        // <Key> <Token> like format, if this is
        // already present we can blindly use the
        // authToken as is instead of adding 'Bearer'
        match self.args.auth_token.split_whitespace().count() {
            2 => {
                request = request.header("Authorization", self.args.auth_token.clone());
            }
            1 => {
                request = request.header("Authorization", format!("{}{}", "Bearer ", self.args.auth_token));
            }
            _ => {}
        }

        Ok(request.header("Content-Type", "application/json"))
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

    pub fn close(&self) -> Result<()> {
        self.cancel.cancel();
        self.http_client.write().take();
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.require_open()?;
        self.init_once.execute(|| self.init_webhook())
    }

    fn require_open(&self) -> Result<()> {
        if self.cancel_ch.is_cancelled() {
            return Err(store::StoreError::NotConnected.into());
        }
        Ok(())
    }

// Only called from init()
    pub(crate) fn init_webhook(&self) -> Result<()> {
        // http.Client{Transport: transport}
        let shared = self.transport.clone().map(|transport_client| (*transport_client).clone()).unwrap_or_default();
        let client = if self.args.client_cert.is_empty() || self.args.client_key.is_empty() { Ok(shared) } else { client_with_certificate(&self.args) };
        client.and_then(|ready| {
            let mut slot = self.http_client.write();
            self.require_open()?;
            *slot = Some(ready);
            drop(slot);
            self.check_active()
        })
    }
}

impl store::Target for WebhookTarget {
    fn name(&self) -> String {
        WebhookTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        WebhookTarget::send_from_store(self, key)
    }
}
