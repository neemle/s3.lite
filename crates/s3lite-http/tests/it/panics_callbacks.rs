//! Panics inside callbacks the crate invokes (wrapped conns, transports, health checks, lookups, connection state
//! callbacks): the panic reaches the caller or ends one task, never poisons shared state, and the next call works.
use crate::common::{get_raw, reply};
use s3lite_gostd::vendor::net_http as nh;
use s3lite_http::internal::deadlineconn::{self as dc, NetConn};
use s3lite_http::internal::http as xhttp;
use s3lite_http::internal::rest;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

struct Quiet(Arc<AtomicBool>);

impl NetConn for Quiet {
    fn Read(&mut self, b: &mut [u8]) -> anyhow::Result<usize> {
        b[0] = 1;
        Ok(1)
    }
    fn Write(&mut self, b: &[u8]) -> anyhow::Result<usize> {
        Ok(b.len())
    }
    fn Close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
    fn SetDeadline(&mut self, _t: Option<std::time::SystemTime>) -> anyhow::Result<()> {
        Ok(())
    }
    fn SetReadDeadline(&mut self, _t: Option<std::time::SystemTime>) -> anyhow::Result<()> {
        if self.0.swap(false, Ordering::SeqCst) {
            panic!("boom: SetReadDeadline of the wrapped conn");
        }
        Ok(())
    }
    fn SetWriteDeadline(&mut self, _t: Option<std::time::SystemTime>) -> anyhow::Result<()> {
        Ok(())
    }
}

#[test]
fn a_panic_in_the_wrapped_conn_does_not_leave_the_deadline_state_locked() {
    let armed = Arc::new(AtomicBool::new(true));
    let mut c = dc::New(Box::new(Quiet(armed))).WithReadDeadline(Duration::from_secs(5));
    let r = s3lite_testkit::catch_panic(|| c.Read(&mut [0u8; 1]));
    assert_eq!(r.err().as_deref(), Some("boom: SetReadDeadline of the wrapped conn"));
    // the state mutex was held during the panic: it must be usable afterwards
    assert_eq!(c.Read(&mut [0u8; 1]).unwrap(), 1);
    c.SetReadDeadline(None).unwrap();
    assert_eq!(c.Write(b"x").unwrap(), 1);
}

struct PanickingTransport(AtomicUsize);

#[async_trait::async_trait]
impl rest::RoundTripper for PanickingTransport {
    async fn RoundTrip(&self, _req: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
        if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("boom: round tripper");
        }
        Ok(rest::HttpResponse {
            Status: "200 OK".into(),
            StatusCode: 200,
            Header: http::HeaderMap::new(),
            Body: Box::new(rest::NopCloser(std::io::Cursor::new(b"fine".to_vec()))),
        })
    }
}

#[tokio::test]
async fn a_panicking_transport_surfaces_to_the_caller_and_leaves_the_client_usable() {
    let c = Arc::new(rest::NewClient(&url::Url::parse("http://n:1").unwrap(), Arc::new(PanickingTransport(AtomicUsize::new(0))), None));
    let c2 = c.clone();
    let joined = tokio::spawn(async move { c2.Call(&CancellationToken::new(), "x", &Default::default(), None, -1).await.map(|_| ()) }).await;
    assert!(joined.unwrap_err().is_panic());
    assert!(c.IsOnline(), "a panic is not a network failure");
    let mut out = c.Call(&CancellationToken::new(), "x", &Default::default(), None, -1).await.unwrap();
    let mut s = String::new();
    std::io::Read::read_to_string(&mut out, &mut s).unwrap();
    assert_eq!(s, "fine");
}

#[tokio::test]
async fn a_panicking_health_check_counts_as_a_failed_probe_and_the_loop_keeps_going() {
    let probes = Arc::new(AtomicUsize::new(0));
    let p = probes.clone();
    let tr = Arc::new(PanickingTransport(AtomicUsize::new(1)));
    let mut c = rest::NewClient(&url::Url::parse("http://n:1").unwrap(), tr, None);
    c.HealthCheckFn = Some(Arc::new(move || {
        let n = p.fetch_add(1, Ordering::SeqCst) + 1;
        Box::pin(async move {
            if n <= 2 {
                panic!("boom: health check {n}");
            }
            true
        })
    }));
    let c = Arc::new(c);
    assert!(c.MarkOffline(&anyhow::anyhow!("down")));
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while !c.IsOnline() {
        assert!(std::time::Instant::now() < until, "the client stayed offline after {} probes", probes.load(Ordering::SeqCst));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(probes.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn a_panic_in_a_lookup_reaches_the_dialing_task_only() {
    let calls = Arc::new(AtomicUsize::new(0));
    let c = calls.clone();
    let lookup: xhttp::LookupHost = Arc::new(move |_ctx, _host| {
        let first = c.fetch_add(1, Ordering::SeqCst) == 0;
        Box::pin(async move {
            if first {
                panic!("boom: lookup");
            }
            Ok(vec!["127.0.0.1".to_string()])
        })
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let dial = xhttp::DialContextWithLookupHost(Some(lookup), None);
    let d2 = dial.clone();
    let joined = tokio::spawn(async move { d2(CancellationToken::new(), "tcp".into(), format!("name.example:{port}")).await.map(|_| ()) }).await;
    assert!(joined.unwrap_err().is_panic());
    assert!(dial(CancellationToken::new(), "tcp".into(), format!("name.example:{port}")).await.is_ok(), "the dialer is reusable after a panic");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panicking_connection_state_callback_costs_only_its_connection() {
    let first = Arc::new(AtomicBool::new(true));
    let f = first.clone();
    let h = nh::HandlerFunc::new(|mut w: nh::ResponseWriterHandle, _r: nh::Request| async move {
        reply(&mut w, 200, "ok");
    });
    let mut srv = xhttp::NewServer(vec!["127.0.0.1:0".to_string()]);
    srv.UseHandler(h);
    srv.http_Server.get_mut().ConnState = Some(Arc::new(move |_c: &dyn std::any::Any, st| {
        if st == xhttp::ConnState::StateNew && f.swap(false, Ordering::SeqCst) {
            panic!("boom: ConnState callback");
        }
    }));
    let srv = Arc::new(srv);
    let run = srv.Init(&s3lite_gostd::vendor::context::Background(), |a: &str, e: &anyhow::Error| panic!("listen {a}: {e}")).await.unwrap();
    tokio::spawn(async move {
        let _ = run().await;
    });
    let addr = srv.listener.lock().as_ref().unwrap().Addrs()[0];
    let _ = get_raw(addr, "/healthy").await; // the doomed connection: an answer or EOF, either is fine
    for _ in 0..2 {
        let r = crate::common::parse_reply(&get_raw(addr, "/healthy").await);
        assert_eq!((r.status, r.text().as_str()), (200, "ok"));
    }
}
