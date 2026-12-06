//! API throttling (`maxClients` of the old chain): while the service is frozen a request waits for the thaw, and at most
//! `api requests_max` requests run at once; the others wait for a free slot up to the deadline and then get 503
//! `TooManyRequests`. The pool is the one the API configuration owns (it is replaced when the configuration changes), so
//! this cannot be a fixed `tower::limit::ConcurrencyLimit`. A slot is held until the response body ended (a GET streams
//! after the service returned).
use s3lite_services::cmd::LifeState;
use crate::call::SharedCall;
use crate::errdoc;
use crate::track::{self, Tally};
use axum::extract::{Extension, Request};
use axum::middleware::Next;
use axum::response::Response;
use http::HeaderValue;
use s3lite_services::cmd::GLOBAL_OBJECT_PERF_USER_METADATA;
use s3lite_types::reloc::api_errors::ERR_TOO_MANY_REQUESTS;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::OwnedSemaphorePermit;
use tokio_util::sync::CancellationToken;

/// How long a request waits for a free slot (`api requests_deadline`; the configuration does not keep the value, the
/// default of the API configuration applies).
const REQUESTS_DEADLINE: Duration = Duration::from_secs(10);

/// The middleware: the request counts as incoming for the statistics, then waits for the thaw and for a slot.
pub(crate) async fn throttle(Extension(call): Extension<SharedCall>, req: Request, next: Next) -> Response {
    let state = call.state;
    state.tele.http_stats.inc_s3_requests_incoming();
    if !req.headers().contains_key(GLOBAL_OBJECT_PERF_USER_METADATA.get()) {
        wait_for_thaw(&state.life).await;
    }
    let Some(pool) = call.host.api.snapshot().get_requests_pool() else {
        return next.run(req).await;
    };
    state.tele.http_stats.add_requests_in_queue(1);
    let waited = tokio::time::timeout(REQUESTS_DEADLINE, pool.sem.clone().acquire_owned()).await;
    state.tele.http_stats.add_requests_in_queue(-1);
    let (cap, in_use) = (pool.cap(), pool.len());
    let mut resp = match waited {
        Ok(Ok(permit)) => hold_until_sent(next.run(req).await, permit),
        _ => errdoc::reply(&call, ERR_TOO_MANY_REQUESTS, None),
    };
    limit_headers(&mut resp, cap, in_use);
    resp
}

/// The slot is released when the body of the response ended (or the client went away).
fn hold_until_sent(resp: Response, permit: OwnedSemaphorePermit) -> Response {
    let (parts, body) = resp.into_parts();
    let release: track::Done = Box::new(move || drop(permit));
    Response::from_parts(parts, track::count(body, Arc::new(Tally::default()), Instant::now(), Some(release)))
}

/// A frozen service (a maintenance freeze of the admin API) holds the requests until it is unfrozen.
async fn wait_for_thaw(life: &LifeState) {
    let frozen = life.service_freeze.read().clone();
    if let Some(value) = frozen {
        // LifeState::freeze_services installs only a cancellation token in this slot.
        let thaw = crate::sure::sure(value.downcast_ref::<CancellationToken>().ok_or("service freeze token"));
        thaw.cancelled().await;
    }
}

fn limit_headers(resp: &mut Response, cap: usize, in_use: usize) {
    let headers = resp.headers_mut();
    headers.insert("x-ratelimit-limit", HeaderValue::from(cap));
    headers.insert("x-ratelimit-remaining", HeaderValue::from(cap.saturating_sub(in_use)));
}

#[cfg(test)]
mod tests;
