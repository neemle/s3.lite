use crate::internal::http as xhttp;
use crate::pkg::net as xnet;
use bytes::Bytes;
use crate::prelude::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use std::io::Read;
use std::sync::atomic::{AtomicI32, AtomicI64, Ordering};
use tokio_util::sync::CancellationToken;
use crate::internal::ioutil::{IoCloser, IoReadCloser};
use s3lite_ctx::Ctx;
use crate::internal::rest::log_hook::{rest_log_event, rest_log_once_if};
use crate::internal::rest::rpc_stats::count_error;
use anyhow::anyhow;
use rand::{RngExt, SeedableRng};
use crate::internal::rest::client::constants::{CLOSED, ERR_CLIENT_CLOSED, LOG_SUBSYS, OFFLINE, ONLINE, STATUS_OK, STATUS_PRECONDITION_FAILED};
use crate::internal::rest::client::request_body::RequestBody;
use crate::internal::rest::client::http_request::HttpRequest;
use crate::internal::rest::client::http_response::HttpResponse;
use crate::internal::rest::client::http_client::HttpClient;
use crate::internal::rest::client::host_port::{attach_body, exponential_backoff_wait, host_with_port, join_path, probe_health, unix_nano, url_values_encode};
use crate::internal::rest::client::network_error::NetworkError;
use crate::internal::rest::client::resp_body_monitor::RespBodyMonitor;
use crate::internal::rest::client::rest_call::RestCall;

/// Client - http based RPC client.
pub struct Client {
    pub connected: AtomicI32, // ref: https://golang.org/pkg/sync/atomic/#pkg-note-BUG
    // _ int32: For 64 bits alignment
    pub last_conn: AtomicI64,

    /// HealthCheckFn is the function set to test for health.
    /// If not set the client will not keep track of health.
    /// Calling this returns true or false if the target
    /// is online or offline.
    pub health_check_fn: Option<Arc<dyn Fn() -> futures::future::BoxFuture<'static, bool> + Send + Sync>>,

    /// HealthCheckRetryUnit will be used to calculate the exponential
    /// backoff when trying to reconnect to an offline node
    pub health_check_reconnect_unit: Duration,

    /// HealthCheckTimeout determines timeout for each call.
    pub health_check_timeout: Duration,

    /// MaxErrResponseSize is the maximum expected response size.
    /// Should only be modified before any calls are made.
    pub max_err_response_size: i64,

    /// Avoid metrics update if set to true
    pub no_metrics: bool,

    pub(crate) http_client: HttpClient,
    pub url: url::Url,
    pub auth: Option<Arc<dyn Fn() -> String + Send + Sync>>,

    pub rw_mutex: parking_lot::RwLock<()>, // mutex for lastErr
    pub last_err: parking_lot::Mutex<Option<String>>, // text of the last error: LastError only prints it
    pub last_err_time: parking_lot::Mutex<SystemTime>,
}

impl Client {
/// Go `c.HealthCheckFn()` (func field).
    pub async fn health_check_fn(&self) -> bool {
        match &self.health_check_fn {
            Some(f) => f().await,
            None => false,
        }
    }

/// Copied from http.NewRequest but implemented to ensure we reuse `url.URL` instance.
    pub fn new_request(&self, ctx: &CancellationToken, method: &str, target_url: url::Url, body: Option<RequestBody>) -> Result<HttpRequest> {
        let host = host_with_port(&target_url);
        let mut request = HttpRequest {
            method: method.to_string(),
            url: target_url,
            proto: "HTTP/1.1".to_string(),
            proto_major: 1,
            proto_minor: 1,
            header: http::HeaderMap::new(),
            body: None,
            get_body: None,
            content_length: 0,
            host,
            ctx: ctx.clone(),
            deadline: None,
        };
        if let Some(body) = body {
            attach_body(&mut request, body);
        }

        if let Some(auth) = &self.auth {
            request.header.insert("Authorization", format!("Bearer {}", auth()).parse()?);
        }
        request.header.insert("X-Minio-Time", http::HeaderValue::from(unix_nano(SystemTime::now())));

        // TODO(port): ctx.Value(mcontext.ContextTraceKey).(*mcontext.TraceCtxt) -> req.Header.Set(xhttp.AmzRequestID, tc.AmzReqID)

        Ok(request)
    }
}

impl Client {
/// CallWithHTTPMethod - make a REST call with context, using a custom HTTP method.
    pub async fn call_with_http_method(self: &Arc<Self>, ctx: &CancellationToken, http_method: &str, call: RestCall<'_>) -> Result<Box<dyn IoReadCloser + Send>> {
        self.ensure_usable()?;
        // client is still connected, attempt the request.
        let request = self.call_request(ctx, http_method, call)?;

        // TODO(port): _, expectTimeouts := ctx.Deadline() - CancellationToken has no deadline
        let expect_timeouts = request.deadline.is_some();

        let host = self.url.host_str().unwrap_or("").to_string();
        let mut response = match self.http_client.execute(request).await {
            Ok(response) => response,
            Err(error) => {
                self.note_network_failure(ctx, &error, expect_timeouts, &host);
                return Err(NetworkError { err: error }.into());
            }
        };

        if response.status_code != STATUS_OK {
            return Err(self.status_error(ctx, response, expect_timeouts, &host));
        }
        if !self.no_metrics {
            response.body = Box::new(RespBodyMonitor {
                read_closer: response.body,
                expect_timeouts,
                error_status_once: std::sync::Once::new(),
            });
        }
        Ok(response.body)
    }

/// A closed client fails with a local error, an offline one with the last error captured.
    fn ensure_usable(&self) -> Result<()> {
        match self.connected.load(Ordering::SeqCst) {
            // client closed, this is usually a manual process
            // so return a local error as client is closed
            CLOSED => Err(NetworkError { err: anyhow!(ERR_CLIENT_CLOSED) }.into()),
            // client offline, return last error captured.
            OFFLINE => Err(NetworkError { err: self.last_error() }.into()),
            _ => Ok(()),
        }
    }

/// The request of a call: the URL of the remote method with its query, and the body.
    fn call_request(&self, ctx: &CancellationToken, http_method: &str, call: RestCall<'_>) -> Result<HttpRequest> {
        // Shallow copy. We don't modify the *UserInfo, if set.
        // All other fields are copied.
        let mut url = self.url.clone();
        url.set_path(&join_path(url.path(), call.rpc_method));
        let query = url_values_encode(call.values);
        url.set_query(if query.is_empty() { None } else { Some(&query) });

        let mut request = self.new_request(ctx, http_method, url, call.body).map_err(|error| NetworkError { err: error })?;
        if call.length > 0 {
            request.content_length = call.length;
        }
        Ok(request)
    }

/// A network failure takes the client offline (and is logged once per outage).
    fn note_network_failure(self: &Arc<Self>, ctx: &CancellationToken, error: &Error, expect_timeouts: bool, host: &str) {
        if !xnet::is_network_or_host_down(error, expect_timeouts) {
            return;
        }
        if !self.no_metrics {
            count_error();
        }
        if self.mark_offline(error) {
            rest_log_once_if(&Ctx::from(ctx), LOG_SUBSYS, &anyhow!("Marking {} offline temporarily; caused by {}", host, error), host);
        }
    }

/// The error of an answer that is not 200: the body of the answer (at most `max_err_response_size` bytes) or its status.
    fn status_error(self: &Arc<Self>, ctx: &CancellationToken, mut response: HttpResponse, expect_timeouts: bool, host: &str) -> Error {
        // If server returns 412 pre-condition failed, it would
        // mean that authentication succeeded, but another
        // side-channel check has failed, we shall take
        // the client offline in such situations.
        // generally all implementations should simply return
        // 403, but in situations where there is a dependency
        // with the caller to take the client offline purpose
        // fully it should make sure to respond with '412'
        // instead, see cmd/storage-rest-server.go for ideas.
        if self.health_check_fn.is_some() && response.status_code == STATUS_PRECONDITION_FAILED {
            let error = anyhow!("Marking {} offline temporarily; caused by PreconditionFailed with drive ID mismatch", host);
            rest_log_once_if(&Ctx::from(ctx), LOG_SUBSYS, &error, host);
            self.mark_offline(&error);
        }
        // Limit the ReadAll(), just in case, because of a bug, the server responds with large data.
        let mut bytes: Vec<u8> = Vec::new();
        let read_result = (&mut response.body).take(self.max_err_response_size as u64).read_to_end(&mut bytes);
        let status = response.status.clone();
        // defer xhttp.DrainBody(resp.Body)
        xhttp::drain_body(Some(response.body));
        if let Err(error) = read_result {
            let error: Error = error.into();
            self.note_network_failure(ctx, &error, expect_timeouts, host);
            return error;
        }
        if bytes.is_empty() {
            return anyhow!(status);
        }
        anyhow!(String::from_utf8_lossy(&bytes).to_string())
    }

/// Call - make a REST call with context.
    pub async fn call(self: &Arc<Self>, ctx: &CancellationToken, call: RestCall<'_>) -> Result<Box<dyn IoReadCloser + Send>> {
        self.call_with_http_method(ctx, "POST", call).await
    }

/// Close closes all idle connections of the underlying http client
    pub fn close(&self) {
        self.connected.store(CLOSED, Ordering::SeqCst);
    }
}

impl Client {
/// IsOnline returns whether the client is likely to be online.
    pub fn is_online(&self) -> bool {
        self.connected.load(Ordering::SeqCst) == ONLINE
    }

/// LastConn returns when the disk was (re-)connected
    pub fn last_conn(&self) -> SystemTime {
        std::time::UNIX_EPOCH + Duration::from_nanos(self.last_conn.load(Ordering::SeqCst) as u64)
    }

/// LastError returns previous error
    pub fn last_error(&self) -> Error {
        let _g = self.rw_mutex.read();
        let time = *self.last_err_time.lock();
        let ts = chrono::DateTime::<chrono::Local>::from(time).to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        match &*self.last_err.lock() {
            Some(error) => anyhow!("[{}] {}", ts, error),
            None => anyhow!("[{}] %!w(<nil>)", ts),
        }
    }
}

impl Client {
pub(crate) fn run_health_check(self: &Arc<Self>) -> bool {
        // Start goroutine that will attempt to reconnect.
        // If server is already trying to reconnect this will have no effect.
        if self.health_check_fn.is_none() || self.connected.compare_exchange(ONLINE, OFFLINE, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return false;
        }
        tokio::spawn(self.clone().reconnect());
        true
    }

/// Probes the health check with exponential back-off until it succeeds or the client is closed.
    async fn reconnect(self: Arc<Self>) {
        let mut back_off = exponential_backoff_wait(
            rand::rngs::StdRng::seed_from_u64(unix_nano(SystemTime::now()) as u64),
            Duration::from_millis(200),
            Duration::from_secs(30),
        );
        let mut attempt: u32 = 0;
        loop {
            if self.connected.load(Ordering::SeqCst) == CLOSED {
                return;
            }
            if probe_health(&self).await {
                self.mark_online();
                return;
            }
            attempt += 1;
            tokio::time::sleep(back_off(attempt)).await;
        }
    }

/// The health check succeeded: an offline client is back online (and says so in the log).
    fn mark_online(&self) {
        if self.connected.compare_exchange(OFFLINE, ONLINE, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return;
        }
        let now = SystemTime::now();
        let disconnected = now.duration_since(self.last_conn()).unwrap_or_default();
        rest_log_event(&Ctx::background(), "healthcheck", "Client '%s' re-connected in %s", &[&self.url.to_string(), &format!("{:?}", disconnected)]);
        self.last_conn.store(unix_nano(now), Ordering::SeqCst);
    }

/// MarkOffline - will mark a client as being offline and spawns
    /// a goroutine that will attempt to reconnect if HealthCheckFn is set.
    /// returns true if the node changed state from online to offline
    pub fn mark_offline(self: &Arc<Self>, err: &Error) -> bool {
        {
            let _g = self.rw_mutex.write();
            *self.last_err.lock() = Some(err.to_string());
            *self.last_err_time.lock() = SystemTime::now();
            self.last_conn.store(unix_nano(SystemTime::now()), Ordering::SeqCst);
        }

        self.run_health_check()
    }
}
