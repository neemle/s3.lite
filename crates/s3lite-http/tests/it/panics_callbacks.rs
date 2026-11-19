//! Panics inside callbacks the crate invokes (wrapped conns, transports, health checks, lookups, connection state
//! callbacks): the panic reaches the caller or ends one task, never poisons shared state, and the next call works.
use s3lite_ctx::Ctx;
use crate::common::{app, get_raw, reply};
use s3lite_http::internal::deadlineconn::{self as dc, NetConn};
use s3lite_http::internal::http as xhttp;
use s3lite_http::internal::rest;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

struct Quiet(Arc<AtomicBool>);

impl NetConn for Quiet {
    fn read_into(&mut self, bytes: &mut [u8]) -> anyhow::Result<usize> {
        bytes[0] = 1;
        Ok(1)
    }
    fn write_from(&mut self, bytes: &[u8]) -> anyhow::Result<usize> {
        Ok(bytes.len())
    }
    fn close(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
    fn set_deadline(&mut self, _t: Option<std::time::SystemTime>) -> anyhow::Result<()> {
        Ok(())
    }
    fn set_read_deadline(&mut self, _t: Option<std::time::SystemTime>) -> anyhow::Result<()> {
        if self.0.swap(false, Ordering::SeqCst) {
            panic!("boom: SetReadDeadline of the wrapped conn");
        }
        Ok(())
    }
    fn set_write_deadline(&mut self, _t: Option<std::time::SystemTime>) -> anyhow::Result<()> {
        Ok(())
    }
}

#[test]
fn a_panic_in_the_wrapped_conn_does_not_leave_the_deadline_state_locked() {
    let armed = Arc::new(AtomicBool::new(true));
    let mut dir = dc::new(Box::new(Quiet(armed))).with_read_deadline(Duration::from_secs(5));
    let panic_result = s3lite_testkit::catch_panic(|| dir.read_into(&mut [0u8; 1]));
    assert_eq!(panic_result.err().as_deref(), Some("boom: SetReadDeadline of the wrapped conn"));
    // the state mutex was held during the panic: it must be usable afterwards
    assert_eq!(dir.read_into(&mut [0u8; 1]).unwrap(), 1);
    dir.set_read_deadline(None).unwrap();
    assert_eq!(dir.write_from(b"x").unwrap(), 1);
}

struct PanickingTransport(AtomicUsize);

#[async_trait::async_trait]
impl rest::RoundTripper for PanickingTransport {
    async fn round_trip(&self, _req: rest::HttpRequest) -> anyhow::Result<rest::HttpResponse> {
        if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
            panic!("boom: round tripper");
        }
        Ok(rest::HttpResponse {
            status: "200 OK".into(),
            status_code: 200,
            header: http::HeaderMap::new(),
            body: Box::new(rest::NopCloser(std::io::Cursor::new(b"fine".to_vec()))),
        })
    }
}

#[tokio::test]
async fn a_panicking_transport_surfaces_to_the_caller_and_leaves_the_client_usable() {
    let dir = Arc::new(rest::new_client(&url::Url::parse("http://n:1").unwrap(), Arc::new(PanickingTransport(AtomicUsize::new(0))), None));
    let c2 = dir.clone();
    let joined = tokio::spawn(async move { c2.call(&CancellationToken::new(), rest::RestCall::new("x", &Default::default())).await.map(|_| ()) }).await;
    assert!(joined.unwrap_err().is_panic());
    assert!(dir.is_online(), "a panic is not a network failure");
    let mut out = dir.call(&CancellationToken::new(), rest::RestCall::new("x", &Default::default())).await.unwrap();
    let mut output = String::new();
    std::io::Read::read_to_string(&mut out, &mut output).unwrap();
    assert_eq!(output, "fine");
}

type HealthCheck = Arc<dyn Fn() -> futures::future::BoxFuture<'static, bool> + Send + Sync>;

/// A health check that panics on its first two probes and succeeds on the third.
fn panicking_health_check(probes: Arc<AtomicUsize>) -> HealthCheck {
    Arc::new(move || {
        let probe = probes.fetch_add(1, Ordering::SeqCst) + 1;
        Box::pin(async move { check_probe(probe) })
    })
}

fn check_probe(probe: usize) -> bool {
    if probe <= 2 {
        panic!("boom: health check {probe}");
    }
    true
}

#[tokio::test]
async fn a_panicking_health_check_counts_as_a_failed_probe_and_the_loop_keeps_going() {
    let probes = Arc::new(AtomicUsize::new(0));
    let test_probes = probes.clone();
    let tr = Arc::new(PanickingTransport(AtomicUsize::new(1)));
    let mut client = rest::new_client(&url::Url::parse("http://n:1").unwrap(), tr, None);
    client.health_check_fn = Some(panicking_health_check(test_probes));
    let client = Arc::new(client);
    assert!(client.mark_offline(&anyhow::anyhow!("down")));
    let until = std::time::Instant::now() + Duration::from_secs(20);
    while !client.is_online() {
        assert!(std::time::Instant::now() < until, "the client stayed offline after {} probes", probes.load(Ordering::SeqCst));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(probes.load(Ordering::SeqCst), 3);
}

fn answer_lookup(first: bool) -> anyhow::Result<Vec<String>> {
    if first {
        panic!("boom: lookup");
    }
    Ok(vec!["127.0.0.1".to_string()])
}

#[tokio::test]
async fn a_panic_in_a_lookup_reaches_the_dialing_task_only() {
    let calls = Arc::new(AtomicUsize::new(0));
    let test_calls = calls.clone();
    let lookup: xhttp::LookupHost = Arc::new(move |_ctx, _host| {
        let first = test_calls.fetch_add(1, Ordering::SeqCst) == 0;
        Box::pin(async move { answer_lookup(first) })
    });
    let tcp_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = tcp_listener.local_addr().unwrap().port();
    let dial = xhttp::dial_context_with_lookup_host(Some(lookup), None);
    let d2 = dial.clone();
    let joined = tokio::spawn(async move { d2(CancellationToken::new(), "tcp".into(), format!("name.example:{port}")).await.map(|_| ()) }).await;
    assert!(joined.unwrap_err().is_panic());
    assert!(dial(CancellationToken::new(), "tcp".into(), format!("name.example:{port}")).await.is_ok(), "the dialer is reusable after a panic");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panicking_connection_state_callback_costs_only_its_connection() {
    let first = Arc::new(AtomicBool::new(true));
    let f = first.clone();
    let router = app(|_req| async move { reply(200, "ok") });
    let mut server = xhttp::new_server(vec!["127.0.0.1:0".to_string()]);
    server.use_fallback(router);
    server.http_server.get_mut().conn_state = Some(Arc::new(move |_c: &dyn std::any::Any, state| {
        if state == xhttp::ConnState::StateNew && f.swap(false, Ordering::SeqCst) {
            panic!("boom: ConnState callback");
        }
    }));
    let server = Arc::new(server);
    let run = server.initialize(&Ctx::background(), |listen_address: &str, error: &anyhow::Error| panic!("listen {listen_address}: {error}")).await.unwrap();
    tokio::spawn(async move {
        let _ = run().await;
    });
    let address = server.listener.lock().as_ref().unwrap().addrs()[0];
    let _ = get_raw(address, "/healthy").await; // the doomed connection: an answer or EOF, either is fine
    for _ in 0..2 {
        let test_reply = crate::common::parse_reply(&get_raw(address, "/healthy").await);
        assert_eq!((test_reply.status, test_reply.text().as_str()), (200, "ok"));
    }
}
