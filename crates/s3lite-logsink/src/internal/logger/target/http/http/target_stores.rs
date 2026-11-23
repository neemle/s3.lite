//! The queue stores of the http log target: the disk queue (when a queue directory is set) and the in-memory one.
use super::target::Target;
use crate::internal::logger::target::http::http::constants::HTTP_LOGGER_EXTENSION;
use crate::internal::store;
use crate::prelude::Result;
use anyhow::anyhow;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use tokio_util::sync::CancellationToken;

impl Target {
    pub(crate) async fn init_disk_store(self: &Arc<Self>, ctx: CancellationToken) -> Result<()> {
        // ctx, cancel := context.WithCancel(ctx)
        let ctx = ctx.child_token();
        *self.store_ctx_cancel.lock() = Some(ctx.clone());

        let queue_store = Arc::new(store::new_queue_store::<Value>(
            &Path::new(&self.config.queue_dir).join(self.name()).to_string_lossy().to_string(),
            self.config.queue_size as u64,
            HTTP_LOGGER_EXTENSION,
        ));

        if let Err(error) = queue_store.open() {
            ctx.cancel();
            return Err(anyhow!("unable to initialize the queue store of {} webhook: {}", self.name(), error));
        }

        *self.store.write() = Some(queue_store.clone());
        // The writer may immediately consume entries migrated from an old target.
        *self.last_started.lock() = Instant::now();
        {
            let me = self.clone();
            let queue_context = ctx.clone();
            tokio::task::spawn_blocking(move || me.start_queue_processor(queue_context, true));
        }
        store::stream_items(queue_store as Arc<dyn store::Store<Value>>, self.clone(), ctx, self.store_log_once());

        Ok(())
    }

    // storeLogOnce adapts the configured log-once callback to what the queue store streams errors into.
    pub(super) fn store_log_once(&self) -> crate::internal::logger::LogOnce {
        let f = self.config.log_once_if.clone();
        Arc::new(move |context, error, id, _| {
            if let Some((f, error)) = f.as_ref().zip(error) {
                f(context.to_token(), error, id);
            }
        })
    }

    pub(crate) async fn init_memory_store(self: &Arc<Self>, ctx: CancellationToken) -> Result<()> {
        let ctx = ctx.child_token();
        *self.store_ctx_cancel.lock() = Some(ctx.clone());
        *self.last_started.lock() = Instant::now();
        {
            let me = self.clone();
            let queue_context = ctx;
            tokio::task::spawn_blocking(move || me.start_queue_processor(queue_context, true));
        }
        Ok(())
    }

pub async fn send(&self, ctx: CancellationToken, payload: &Payload<'_>, timeout: Duration) -> Result<()> {
        let result = self.send_(ctx, payload, timeout).await;
        // defer func() { ... }()
        match &result {
            Err(error) => {
                if xnet::is_network_or_host_down(error, false) {
                    self.set_status_unless_closed(STATUS_OFFLINE);
                }
                self.failed_messages.fetch_add(payload.count as i64, Ordering::SeqCst);
            }
            Ok(()) => {
                self.set_status_unless_closed(STATUS_ONLINE);
            }
        }
        result
    }

// setStatusUnlessClosed records the result of a send. A send that was in flight while Cancel ran must not turn the
    // closed target back into an online one (it would then keep its entries instead of handing them to the migrate
    // target, and drop them once its queue is closed).
    pub(super) fn set_status_unless_closed(&self, status: i32) {
        let _ = self.status.try_update(Ordering::SeqCst, Ordering::SeqCst, |current| if current == STATUS_CLOSED { None } else { Some(status) });
    }

pub(super) async fn send_(&self, ctx: CancellationToken, payload: &Payload<'_>, timeout: Duration) -> Result<()> {
        // ctx, cancel := context.WithTimeout(ctx, timeout); defer cancel()
        let ctx = ctx.child_token();
        let _cancel = ctx.clone().drop_guard();

        let request = self.build_request(payload)?;
        let transport = self.config.transport.clone().unwrap_or_else(|| DEFAULT_TRANSPORT.clone());
        let sent = tokio::select! {
            result = tokio::time::timeout(timeout, transport.round_trip(request)) => {
                result.unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
            }
            _ = ctx.cancelled() => Err(anyhow!("context canceled")),
        };
        // The response is buffered by the transport: nothing is left to drain.
        let response = sent.map_err(|error| {
            anyhow!("{} returned '{}', please check your endpoint configuration", self.endpoint(), error)
        })?;
        self.check_status(response.status())
    }

// buildRequest is the POST of one payload with the headers the log endpoint expects.
    pub(super) fn build_request(&self, payload: &Payload<'_>) -> Result<::http::Request<Bytes>> {
        let mut req = ::http::Request::post(self.endpoint())
            .header(WEBHOOK_EVENT_PAYLOAD_COUNT, payload.count.to_string())
            .header(SRV_VERSION, logger::server_version())
            .header(SRV_DEPLOYMENT_ID, logger::deployment_id())
            // Set user-agent to indicate s3.lite release
            // version to the configured log endpoint
            .header("User-Agent", self.config.user_agent.as_str());
        if payload.content_type != "" {
            req = req.header(CONTENT_TYPE, payload.content_type);
        }
        if self.config.auth_token != "" {
            req = req.header("Authorization", self.config.auth_token.as_str());
        }
        req.body(Bytes::copy_from_slice(payload.bytes))
            .map_err(|error| anyhow!("invalid configuration for '{}'; {}", self.endpoint(), error))
    }

    pub(super) fn check_status(&self, status: ::http::StatusCode) -> Result<()> {
        if status.is_success() {
            // accepted HTTP status codes.
            return Ok(());
        } else if status == ::http::StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "{} returned '{}', please check if your auth token is correctly set", self.endpoint(), status
            ));
        }
        Err(anyhow!("{} returned '{}', please check your endpoint configuration", self.endpoint(), status))
    }
}

    pub(crate) async fn init_memory_store(self: &Arc<Self>, ctx: CancellationToken) -> Result<()> {
        let ctx = ctx.child_token();
        *self.store_ctx_cancel.lock() = Some(ctx.clone());
        *self.last_started.lock() = Instant::now();
        {
            let me = self.clone();
            let queue_context = ctx;
            tokio::task::spawn_blocking(move || me.start_queue_processor(queue_context, true));
        }
        Ok(())
    }

pub async fn send(&self, ctx: CancellationToken, payload: &Payload<'_>, timeout: Duration) -> Result<()> {
        let result = self.send_(ctx, payload, timeout).await;
        // defer func() { ... }()
        match &result {
            Err(error) => {
                if xnet::is_network_or_host_down(error, false) {
                    self.set_status_unless_closed(STATUS_OFFLINE);
                }
                self.failed_messages.fetch_add(payload.count as i64, Ordering::SeqCst);
            }
            Ok(()) => {
                self.set_status_unless_closed(STATUS_ONLINE);
            }
        }
        result
    }

// setStatusUnlessClosed records the result of a send. A send that was in flight while Cancel ran must not turn the
    // closed target back into an online one (it would then keep its entries instead of handing them to the migrate
    // target, and drop them once its queue is closed).
    pub(super) fn set_status_unless_closed(&self, status: i32) {
        let _ = self.status.try_update(Ordering::SeqCst, Ordering::SeqCst, |current| if current == STATUS_CLOSED { None } else { Some(status) });
    }

pub(super) async fn send_(&self, ctx: CancellationToken, payload: &Payload<'_>, timeout: Duration) -> Result<()> {
        // ctx, cancel := context.WithTimeout(ctx, timeout); defer cancel()
        let ctx = ctx.child_token();
        let _cancel = ctx.clone().drop_guard();

        let request = self.build_request(payload)?;
        let transport = self.config.transport.clone().unwrap_or_else(|| DEFAULT_TRANSPORT.clone());
        let sent = tokio::select! {
            result = tokio::time::timeout(timeout, transport.round_trip(request)) => {
                result.unwrap_or_else(|_| Err(anyhow!("context deadline exceeded")))
            }
            _ = ctx.cancelled() => Err(anyhow!("context canceled")),
        };
        // The response is buffered by the transport: nothing is left to drain.
        let response = sent.map_err(|error| {
            anyhow!("{} returned '{}', please check your endpoint configuration", self.endpoint(), error)
        })?;
        self.check_status(response.status())
    }

// buildRequest is the POST of one payload with the headers the log endpoint expects.
    pub(super) fn build_request(&self, payload: &Payload<'_>) -> Result<::http::Request<Bytes>> {
        let mut req = ::http::Request::post(self.endpoint())
            .header(WEBHOOK_EVENT_PAYLOAD_COUNT, payload.count.to_string())
            .header(SRV_VERSION, logger::server_version())
            .header(SRV_DEPLOYMENT_ID, logger::deployment_id())
            // Set user-agent to indicate s3.lite release
            // version to the configured log endpoint
            .header("User-Agent", self.config.user_agent.as_str());
        if payload.content_type != "" {
            req = req.header(CONTENT_TYPE, payload.content_type);
        }
        if self.config.auth_token != "" {
            req = req.header("Authorization", self.config.auth_token.as_str());
        }
        req.body(Bytes::copy_from_slice(payload.bytes))
            .map_err(|error| anyhow!("invalid configuration for '{}'; {}", self.endpoint(), error))
    }

    pub(super) fn check_status(&self, status: ::http::StatusCode) -> Result<()> {
        if status.is_success() {
            // accepted HTTP status codes.
            return Ok(());
        } else if status == ::http::StatusCode::FORBIDDEN {
            return Err(anyhow!(
                "{} returned '{}', please check if your auth token is correctly set", self.endpoint(), status
            ));
        }
        Err(anyhow!("{} returned '{}', please check your endpoint configuration", self.endpoint(), status))
    }
}
