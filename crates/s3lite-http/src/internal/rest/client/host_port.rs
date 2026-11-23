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
use crate::internal::rest::client::constants::ONLINE;
use crate::internal::rest::client::nop_closer::NopCloser;
use crate::internal::rest::client::no_body::NoBody;
use crate::internal::rest::client::request_body::RequestBody;
use crate::internal::rest::client::http_request::HttpRequest;
use crate::internal::rest::client::round_tripper::RoundTripper;
use crate::internal::rest::client::http_client::HttpClient;
use crate::internal::rest::client::client::Client;

/// The host of a URL with its port (`host:port`, or just `host` when the URL names no port).
pub(super) fn host_with_port(target: &url::Url) -> String {
    target
        .host_str()
        .map(|host| match target.port() {
            Some(port) => format!("{}:{}", host, port),
            None => host.to_string(),
        })
        .unwrap_or_default()
}

/// The path of an RPC method under the path of the URL (rooted, as a URL path is): `path.Join` of the two, cleaned: `.` and
/// repeated slashes drop out and `..` removes the segment before it (it stops at the root).
pub(super) fn join_path(url_path: &str, rpc_method: &str) -> String {
    let mut segments: Vec<&str> = Vec::new();
    for segment in url_path.split('/').chain(rpc_method.split('/')) {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            part => segments.push(part),
        }
    }
    format!("/{}", segments.join("/"))
}

/// url.Values.Encode()
pub(super) fn url_values_encode(values: &HashMap<String, Vec<String>>) -> String {
    if values.is_empty() {
        return String::new();
    }
    let mut keys: Vec<&String> = values.keys().collect();
    keys.sort();
    let mut ser = url::form_urlencoded::Serializer::new(String::new());
    for k in keys {
        for value in &values[k] {
            ser.append_pair(k, value);
        }
    }
    ser.finish()
}

/// Nanoseconds since the epoch (the clock of a node is never before it).
pub(super) fn unix_nano(time: SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as i64
}

/// Gives the request its body: the in-memory ones can be read again (`get_body`), a reader only once.
pub(super) fn attach_body(request: &mut HttpRequest, body: RequestBody) {
    match body {
        RequestBody::Buffer(snapshot) | RequestBody::BytesReader(snapshot) | RequestBody::StringsReader(snapshot) => {
            request.body = Some(Box::new(NopCloser(std::io::Cursor::new(snapshot.clone()))));
            request.content_length = snapshot.len() as i64;
            request.get_body = Some(Arc::new(move || {
                let cursor = std::io::Cursor::new(snapshot.clone());
                Ok(Box::new(NopCloser(cursor)) as Box<dyn IoReadCloser + Send>)
            }));
        }
        RequestBody::Reader(reader) => {
            request.body = Some(reader);
            // This is where we'd set it to -1 (at least
            // if body != NoBody) to mean unknown, but
            // that broke people during the Go 1.8 testing
            // period. People depend on it being 0 I
            // guess. Maybe retry later. See Issue 18117.
        }
    }
    // For client requests, Request.ContentLength of 0
    // means either actually 0, or unknown. The only way
    // to explicitly say that the ContentLength is zero is
    // to set the Body to nil. But turns out too much code
    // depends on NewRequest returning a non-nil Body,
    // so we use a well-known ReadCloser variable instead
    // and have the http package also treat that sentinel
    // variable to mean explicitly zero.
    if request.get_body.is_some() && request.content_length == 0 {
        request.body = Some(Box::new(NoBody));
        request.get_body = Some(Arc::new(|| Ok(Box::new(NoBody) as Box<dyn IoReadCloser + Send>)));
    }
}

/// NewClient - returns new REST client.
/// (Go returns *Client; callers wrap the result in Arc once HealthCheckFn etc. are configured.)
pub fn new_client(target: &url::Url, round_tripper: Arc<dyn RoundTripper>, auth: Option<Arc<dyn Fn() -> String + Send + Sync>>) -> Client {
    // Transport is exactly same as Go default in https://golang.org/pkg/net/http/#RoundTripper
    // except custom DialContext and TLSClientConfig.
    Client {
        http_client: HttpClient { transport: round_tripper },
        url: target.clone(),
        auth,
        connected: AtomicI32::new(ONLINE),
        last_conn: AtomicI64::new(unix_nano(SystemTime::now())),
        max_err_response_size: 4096,
        health_check_reconnect_unit: Duration::from_millis(200),
        health_check_timeout: Duration::from_secs(1),
        health_check_fn: None,
        no_metrics: false,
        rw_mutex: parking_lot::RwLock::new(()),
        last_err: parking_lot::Mutex::new(None),
        last_err_time: parking_lot::Mutex::new(SystemTime::UNIX_EPOCH),
    }
}

/// computes the exponential backoff duration according to
/// https://www.awsarchitectureblog.com/2015/03/backoff.html
pub fn exponential_backoff_wait(mut rng: rand::rngs::StdRng, unit: Duration, max_sleep: Duration) -> Box<dyn FnMut(u32) -> Duration + Send> {
    if unit > Duration::from_secs(3600) {
        // Protect against integer overflow
        panic!("unit cannot exceed one hour");
    }
    Box::new(move |mut attempt: u32| -> Duration {
        if attempt > 16 {
            // Protect against integer overflow
            attempt = 16;
        }
        // sleep = random_between(unit, min(cap, base * 2 ** attempt))
        let mut sleep = std::cmp::min(unit * (1u32 << attempt), max_sleep);
        let sub = Duration::from_nanos((rng.random::<f64>() * (sleep.saturating_sub(unit)).as_nanos() as f64) as u64);
        sleep -= sub;
        sleep
    })
}

// probeHealth runs one HealthCheckFn call. A panic inside the callback counts as a failed probe: in Go the process
// would die, here the reconnect task must not end silently, because the client would then stay offline forever.
pub(super) async fn probe_health(client: &Arc<Client>) -> bool {
    use futures::FutureExt;
    let check = client.health_check_fn.as_ref().unwrap().clone();
    std::panic::AssertUnwindSafe(async move { check().await }).catch_unwind().await.unwrap_or(false)
}
