//! API throttling (`maxClients` of the old chain): while the service is frozen a request waits for the thaw, and at most
//! `api requests_max` requests run at once; the others wait for a free slot up to the deadline and then get 503
//! `TooManyRequests`. The pool is the one the API configuration owns (it is replaced when the configuration changes), so
//! this cannot be a fixed `tower::limit::ConcurrencyLimit`. A slot is held until the response body ended (a GET streams
//! after the service returned).
use crate::call::SharedCall;
use crate::errdoc;
use crate::track::{self, Tally};
use axum::extract::{Extension, Request};
use axum::middleware::Next;
use axum::response::Response;
use http::HeaderValue;
use s3lite_services::cmd::{GLOBAL_OBJECT_PERF_USER_METADATA, AppState};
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
    if !req.headers().contains_key(GLOBAL_OBJECT_PERF_USER_METADATA) {
        wait_for_thaw(state).await;
    }
    let Some(pool) = state.cfg.api_config.get_requests_pool() else {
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
async fn wait_for_thaw(state: &AppState) {
    let frozen = state.life.service_freeze.read().clone();
    if let Some(value) = frozen
        && let Some(thaw) = value.downcast_ref::<CancellationToken>()
    {
        thaw.cancelled().await;
    }
}

fn limit_headers(resp: &mut Response, cap: usize, in_use: usize) {
    let headers = resp.headers_mut();
    headers.insert("x-ratelimit-limit", HeaderValue::from(cap));
    headers.insert("x-ratelimit-remaining", HeaderValue::from(cap.saturating_sub(in_use)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http_body_util::BodyExt;
    use s3lite_services::cmd::RequestsPool;

    #[tokio::test]
    async fn the_slot_is_held_until_the_body_ended() {
        let pool = RequestsPool::new(2);
        let permit = pool.sem.clone().acquire_owned().await.unwrap();
        let chunks = futures::stream::iter([Ok::<_, std::io::Error>(bytes::Bytes::from("ab")), Ok(bytes::Bytes::from("cd"))]);
        let resp = hold_until_sent(Response::new(Body::from_stream(chunks)), permit);
        assert_eq!(pool.len(), 1);
        let mut body = resp.into_body();
        body.frame().await.unwrap().unwrap();
        assert_eq!(pool.len(), 1, "the body is not over yet");
        while body.frame().await.is_some() {}
        assert_eq!(pool.len(), 0, "the slot went back with the end of the body");
    }

    #[tokio::test]
    async fn a_dropped_response_gives_the_slot_back() {
        let pool = RequestsPool::new(1);
        let permit = pool.sem.clone().acquire_owned().await.unwrap();
        let resp = hold_until_sent(Response::new(Body::from("x")), permit);
        assert_eq!(pool.len(), 1);
        drop(resp);
        assert_eq!(pool.len(), 0);
    }

    #[test]
    fn the_limit_headers_say_how_many_slots_are_free() {
        let mut resp = Response::new(Body::empty());
        limit_headers(&mut resp, 8, 3);
        assert_eq!(resp.headers()["x-ratelimit-limit"], "8");
        assert_eq!(resp.headers()["x-ratelimit-remaining"], "5");
    }
}
