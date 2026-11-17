//! Byte counters around the bodies of a call: the request body (bytes in) and the response body (bytes out, time to first
//! byte). The response counter also tells when the call is over, because the body of a GET streams after the service
//! returned: the envelope registers the closing work (statistics, audit, trace) as the `done` hook of the response body,
//! which runs once, when the body ended or was dropped (a client that went away).
use axum::body::Body;
use hyper::body::{Frame, SizeHint};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

/// Bytes seen and the time of the first data frame.
#[derive(Default)]
pub(crate) struct Tally {
    bytes: AtomicU64,
    first_ns: AtomicU64,
}

impl Tally {
    fn add(&self, n: usize, since: Instant) {
        self.bytes.fetch_add(n as u64, Ordering::Relaxed);
        let ns = since.elapsed().as_nanos().max(1) as u64;
        let _ = self.first_ns.compare_exchange(0, ns, Ordering::Relaxed, Ordering::Relaxed);
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// When the first data frame passed, counted from `since` of the counted body.
    pub(crate) fn first(&self) -> Option<Duration> {
        match self.first_ns.load(Ordering::Relaxed) {
            0 => None,
            ns => Some(Duration::from_nanos(ns)),
        }
    }
}

pub(crate) type Done = Box<dyn FnOnce() + Send>;

struct CountBody {
    inner: Body,
    tally: Arc<Tally>,
    since: Instant,
    done: Option<Done>,
}

impl CountBody {
    fn finish(&mut self) {
        if let Some(done) = self.done.take() {
            done();
        }
    }
}

impl hyper::body::Body for CountBody {
    type Data = bytes::Bytes;
    type Error = axum::Error;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<bytes::Bytes>, axum::Error>>> {
        let polled = Pin::new(&mut self.inner).poll_frame(cx);
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    self.tally.add(data.len(), self.since);
                }
            }
            Poll::Ready(None | Some(Err(_))) => self.finish(),
            Poll::Pending => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.inner.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.inner.size_hint()
    }
}

impl Drop for CountBody {
    fn drop(&mut self) {
        self.finish();
    }
}

/// The body with a counter; `done` (if any) runs once when the body ended or is dropped.
pub(crate) fn count(inner: Body, tally: Arc<Tally>, since: Instant, done: Option<Done>) -> Body {
    Body::new(CountBody { inner, tally, since, done })
}
