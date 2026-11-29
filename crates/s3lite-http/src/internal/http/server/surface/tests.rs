use super::{ReqEnd, SharedIncoming, guarded, shutdown_reply};
use super::{SurfaceGate, enter_gate};
use crate::internal::http::listener::{IdleConn, IdleHandle};
use crate::internal::http::server::ConnState;
use crate::internal::http::server::active_tracker::ActiveTracker;
use crate::internal::http::server::fallback::{box_fallback, expectation_failed, not_found_fallback};
use crate::internal::http::server::serve_cfg::ServeCfg;
use axum::body::Body;
use bytes::Bytes;
use http_body_util::{BodyExt, StreamBody};
use hyper::body::{Body as _, Frame};
use s3lite_ctx::Ctx;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};
use tokio::sync::oneshot;

#[test]
fn the_gate_counts_a_request_in_and_refuses_it_in_shutdown_and_a_server_without_a_gate_lets_every_request_in() {
    assert!(enter_gate(&None));
    let gate = SurfaceGate {
        in_shutdown: Arc::new(AtomicU32::new(0)),
        request_count: Arc::new(AtomicI32::new(0)),
    };
    assert!(enter_gate(&Some(gate.clone())));
    assert_eq!(gate.request_count.load(Ordering::SeqCst), 1);
    gate.in_shutdown.store(1, Ordering::SeqCst);
    assert!(!enter_gate(&Some(gate.clone())));
    assert_eq!(gate.request_count.load(Ordering::SeqCst), 1);
}

fn tracker() -> (Arc<ActiveTracker>, Arc<Mutex<Vec<ConnState>>>) {
    let states = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&states);
    let serve = Arc::new(ServeCfg {
        fallback: box_fallback(not_found_fallback()),
        tls: None,
        conn_state: Arc::new(move |connection, state| {
            assert!(connection.is::<IdleHandle>());
            recorded.lock().unwrap().push(state);
        }),
        idle_timeout: Duration::ZERO,
        read_timeout: Duration::ZERO,
        read_header_timeout: Duration::ZERO,
        write_timeout: Duration::ZERO,
        max_header_bytes: 4096,
        base_ctx: Ctx::background(),
        error_log: None,
        surfaces: Vec::new(),
        gate: None,
        front: None,
        source_trust: Arc::default(),
    });
    let (connection, _peer) = tokio::io::duplex(8);
    let idle = IdleConn::new(Box::new(connection), Duration::ZERO, Duration::ZERO).handle();
    let tracker = Arc::new(ActiveTracker {
        n: 0.into(),
        serve,
        idle,
        h2: false,
        tls: None,
    });
    (tracker, states)
}

#[tokio::test]
async fn responses_hold_their_request_guards_until_each_body_is_dropped() {
    let (tracker, states) = tracker();
    let connection = Ctx::background();
    let first = connection.child();
    let second = connection.child();
    let count = Arc::new(AtomicI32::new(2));
    let end = |context: &Ctx| ReqEnd {
        ctx: context.clone(),
        drain: None,
        count: Some(Arc::clone(&count)),
        expect100: false,
    };
    let mut first_response = guarded(
        hyper::Response::builder()
            .status(206)
            .header("content-type", "text/plain")
            .body(Body::from("part"))
            .unwrap(),
        tracker.begin(),
        end(&first),
    );
    let second_response = guarded(
        hyper::Response::new(Body::from("unread")),
        tracker.begin(),
        end(&second),
    );
    assert_eq!(states.lock().unwrap().as_slice(), [ConnState::StateActive]);
    assert_eq!(tracker.n.load(Ordering::SeqCst), 2);
    assert_eq!(first_response.status(), 206);
    assert_eq!(first_response.headers()["content-type"], "text/plain");
    let body = first_response.body_mut();
    assert_eq!(body.size_hint().exact(), Some(4));
    assert!(!body.is_end_stream());
    assert_eq!(
        body.frame().await.unwrap().unwrap().into_data().unwrap().as_ref(),
        b"part"
    );
    assert!(body.frame().await.is_none());
    assert!(body.is_end_stream());
    assert_eq!(body.size_hint().exact(), Some(0));
    assert!(first.err().is_none());

    drop(first_response);
    assert!(first.err().is_some());
    assert!(second.err().is_none());
    assert_eq!(tracker.n.load(Ordering::SeqCst), 1);
    assert_eq!(count.load(Ordering::SeqCst), 1);
    assert_eq!(states.lock().unwrap().as_slice(), [ConnState::StateActive]);

    drop(second_response);
    assert!(second.err().is_some());
    assert!(connection.err().is_none());
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert_eq!(tracker.n.load(Ordering::SeqCst), 0);
    assert_eq!(
        states.lock().unwrap().as_slice(),
        [ConnState::StateActive, ConnState::StateIdle]
    );
}

#[tokio::test]
async fn a_guarded_response_passes_trailers_and_keeps_the_body_error() {
    let (tracker, states) = tracker();
    let connection = Ctx::background();
    let success = connection.child();
    let mut trailers = hyper::HeaderMap::new();
    trailers.insert("x-result", hyper::header::HeaderValue::from_static("partial"));
    let complete = futures::stream::iter([
        Ok::<_, io::Error>(Frame::data(Bytes::from_static(b"partial payload"))),
        Ok(Frame::trailers(trailers.clone())),
    ]);
    let mut response = guarded(
        hyper::Response::new(Body::new(StreamBody::new(complete))),
        tracker.begin(),
        ReqEnd {
            ctx: success.clone(),
            drain: None,
            count: None,
            expect100: false,
        },
    );
    let body = response.body_mut();
    assert_eq!(
        body.frame().await.unwrap().unwrap().into_data().unwrap().as_ref(),
        b"partial payload"
    );
    assert_eq!(body.frame().await.unwrap().unwrap().into_trailers().unwrap(), trailers);
    assert!(body.frame().await.is_none());
    drop(response);
    assert!(success.err().is_some());

    let failed = connection.child();
    let interrupted = futures::stream::iter([
        Ok(Frame::data(Bytes::from_static(b"started"))),
        Err(io::Error::new(io::ErrorKind::BrokenPipe, "response source stopped")),
    ]);
    let mut response = guarded(
        hyper::Response::new(Body::new(StreamBody::new(interrupted))),
        tracker.begin(),
        ReqEnd {
            ctx: failed.clone(),
            drain: None,
            count: None,
            expect100: false,
        },
    );
    let body = response.body_mut();
    assert_eq!(
        body.frame().await.unwrap().unwrap().into_data().unwrap().as_ref(),
        b"started"
    );
    let error = body.frame().await.unwrap().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::Other);
    assert_eq!(error.to_string(), "response source stopped");
    assert!(failed.err().is_none());
    drop(response);
    assert!(failed.err().is_some());
    assert!(connection.err().is_none());
    assert_eq!(
        states.lock().unwrap().as_slice(),
        [
            ConnState::StateActive,
            ConnState::StateIdle,
            ConnState::StateActive,
            ConnState::StateIdle
        ]
    );
}

struct DrainProbe {
    remaining: &'static [u8],
    finished: Option<oneshot::Sender<usize>>,
}

impl AsyncRead for DrainProbe {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let size = self.remaining.len().min(buffer.remaining());
        buffer.put_slice(&self.remaining[..size]);
        self.remaining = &self.remaining[size..];
        Poll::Ready(Ok(()))
    }
}

impl Drop for DrainProbe {
    fn drop(&mut self) {
        let _ = self.finished.take().unwrap().send(self.remaining.len());
    }
}

#[tokio::test]
async fn unread_request_bytes_are_drained_only_when_continue_is_not_still_expected() {
    for (expect100, read_first, bytes_left) in [(false, false, 0), (true, false, 4), (true, true, 0)] {
        let (finished, remaining) = oneshot::channel();
        let reader: Pin<Box<dyn AsyncRead + Send>> = Box::pin(DrainProbe {
            remaining: b"body",
            finished: Some(finished),
        });
        let incoming = SharedIncoming(Arc::new(Mutex::new(reader)), Arc::default());
        if read_first {
            let mut service_reader = SharedIncoming(incoming.0.clone(), incoming.1.clone());
            assert_eq!(service_reader.read_u8().await.unwrap(), b'b');
        }
        assert_eq!(incoming.was_polled(), read_first);

        let ctx = Ctx::background();
        let count = Arc::new(AtomicI32::new(1));
        let end = ReqEnd {
            ctx: ctx.clone(),
            drain: Some(incoming),
            count: Some(count.clone()),
            expect100,
        };
        drop(end);
        assert_eq!(count.load(Ordering::SeqCst), 0);
        assert!(ctx.err().is_some());
        assert_eq!(
            remaining.await.unwrap(),
            bytes_left,
            "expect100={expect100}, read_first={read_first}"
        );
    }
}

#[tokio::test]
async fn rejected_requests_keep_their_connection_guards_until_the_reply_is_sent() {
    let (tracker, states) = tracker();
    let unavailable = shutdown_reply(tracker.begin());
    assert_eq!(unavailable.status(), 503);
    assert_eq!(unavailable.headers()["connection"], "close");
    assert_eq!(unavailable.headers()["retry-after"], "60");
    assert_eq!(tracker.n.load(Ordering::SeqCst), 1);
    assert_eq!(
        unavailable.into_body().collect().await.unwrap().to_bytes().as_ref(),
        b"http: Server closed"
    );

    let rejected = expectation_failed(tracker.begin());
    assert_eq!(rejected.status(), 417);
    assert_eq!(rejected.headers()["connection"], "close");
    assert_eq!(rejected.headers()["content-length"], "0");
    assert!(rejected.body().is_end_stream());
    assert_eq!(tracker.n.load(Ordering::SeqCst), 1);
    assert!(rejected.into_body().collect().await.unwrap().to_bytes().is_empty());
    assert_eq!(tracker.n.load(Ordering::SeqCst), 0);
    assert_eq!(
        states.lock().unwrap().as_slice(),
        [
            ConnState::StateActive,
            ConnState::StateIdle,
            ConnState::StateActive,
            ConnState::StateIdle
        ]
    );
}
