use super::*;
use crate::cmd::NoPeers;
use futures::StreamExt;
use s3lite_kernel::domain::kernel::roundtrip::{ReqBody, RoundTripper, empty_body};
use std::sync::atomic::AtomicUsize;

struct BenchmarkPeer {
    calls: AtomicUsize,
    reader: Option<Arc<NetperfReader>>,
}

#[async_trait::async_trait]
impl RoundTripper for BenchmarkPeer {
    async fn round_trip_streaming(&self, request: ::http::Request<ReqBody>) -> Result<::http::Response<ReqBody>> {
        assert_eq!(request.method(), ::http::Method::POST);
        assert!(request.uri().path().ends_with(crate::cmd::PEER_REST_METHOD_DEV_NULL));
        self.calls.fetch_add(1, Ordering::SeqCst);

        let Some(reader) = &self.reader else {
            return Err(anyhow::anyhow!("peer rejected benchmark traffic"));
        };
        let mut body = s3lite_kernel::domain::kernel::roundtrip::body_reader(request.into_body());
        let mut received = [0; 32];
        tokio::io::AsyncReadExt::read_exact(&mut body, &mut received).await?;
        reader.eof.cancel();
        assert_eq!(received, reader.buf[..received.len()]);
        Ok(::http::Response::new(empty_body()))
    }
}

fn benchmark_peer(transport: Arc<dyn RoundTripper>) -> Arc<PeerRESTClient> {
    use crate::cmd::{new_peer_rest_client, rpc_host_of};
    use s3lite_kernel::domain::kernel::net::must_parse_host;

    let app = Box::leak(Box::new(AppState::new()));
    app.infra.internode_transport.svc_set(Some(transport));
    Arc::new(new_peer_rest_client(&must_parse_host("west.example.test:9000"), "http://west.example.test:9000", rpc_host_of(app)))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_peer_benchmark_sender_streams_the_reader_until_the_run_ends() {
    let reader = NetperfReader::random();
    let transport = Arc::new(BenchmarkPeer { calls: AtomicUsize::new(0), reader: Some(reader.clone()) });
    let peer = benchmark_peer(transport.clone());
    let errors = Arc::new(parking_lot::Mutex::new(String::new()));

    send_to_peer(peer, Ctx::background(), reader.clone(), errors.clone()).await;

    assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
    assert!(reader.eof.is_cancelled());
    assert!(reader.bytes_sent.load(Ordering::SeqCst) >= 32);
    assert!(errors.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_small_cluster_benchmark_waits_for_its_peer_senders_and_reports_a_rejection() {
    let transport = Arc::new(BenchmarkPeer { calls: AtomicUsize::new(0), reader: None });
    let peer = benchmark_peer(transport.clone());
    let report = netperf_with_peers(&NetPerfRX::default(), &[peer], &Ctx::background(), Duration::from_millis(1)).await;

    assert_eq!(transport.calls.load(Ordering::SeqCst), 16);
    assert!(report.error.contains("west.example.test:9000"));
    assert!(report.error.contains("peer rejected benchmark traffic"));
    assert_eq!(report.rx, 0);
}

struct PendingBenchmarkPeer {
    started: tokio::sync::mpsc::UnboundedSender<()>,
    released: tokio::sync::mpsc::UnboundedSender<()>,
}

struct LiveRequest<'a>(&'a tokio::sync::mpsc::UnboundedSender<()>);

impl Drop for LiveRequest<'_> {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

#[async_trait::async_trait]
impl RoundTripper for PendingBenchmarkPeer {
    async fn round_trip_streaming(&self, request: ::http::Request<ReqBody>) -> Result<::http::Response<ReqBody>> {
        assert!(request.uri().path().ends_with(crate::cmd::PEER_REST_METHOD_DEV_NULL));
        let _request = LiveRequest(&self.released);
        self.started.send(()).unwrap();
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_node_benchmark_releases_pending_peer_requests() {
    let (started, mut starts) = tokio::sync::mpsc::unbounded_channel();
    let (released, mut releases) = tokio::sync::mpsc::unbounded_channel();
    let peers = [benchmark_peer(Arc::new(PendingBenchmarkPeer { started, released }))];
    let ctx = Ctx::background().child();
    let rx = NetPerfRX::default();
    let cancel_and_wait_for_peers = async {
        for _ in 0..16 {
            starts.recv().await.expect("the peer started a request");
        }
        ctx.cancel();
        for _ in 0..16 {
            releases.recv().await.expect("the pending request was released");
        }
    };
    let run = netperf_with_peers(&rx, &peers, &ctx, Duration::from_secs(30));

    let (report, ()) = tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(run, cancel_and_wait_for_peers)
    }).await.expect("cancellation releases all peer requests before the measurement window ends");

    assert_eq!(report.error, s3lite_ctx::CtxError::Canceled.to_string());
    assert_eq!((report.rx, report.tx), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_single_node_has_no_peer_traffic_in_the_network_speed_report() {
    let app = Box::leak(Box::new(AppState::new()));
    *app.notify.notification_sys.write() = Some(Arc::new(NoPeers));

    let report = netperf(app, &Ctx::background(), Duration::from_secs(2)).await;

    assert_eq!(report.rx, 0);
    assert_eq!(report.tx, 0);
    assert!(report.error.is_empty());
    assert_eq!(app.infra.net_perf_rx.sample(), (0.0, chrono::Duration::zero()));
}

#[tokio::test]
async fn site_netperf_requires_configured_site_replication() {
    let app = Box::leak(Box::new(AppState::new()));
    let report = site_netperf(app, &Ctx::background(), Duration::from_secs(2)).await;
    assert_eq!(report.error, "site replication is not configured");
    assert_eq!(report.total_conn, 0);
}

#[tokio::test]
async fn the_send_stream_and_reader_stop_and_keep_their_byte_count_when_the_run_ends() {
    let reader = NetperfReader::random();
    let mut adapter = NetperfArcReader(reader.clone());
    let mut bytes = [0; 8];
    assert_eq!(adapter.read(&mut bytes).unwrap(), bytes.len());
    assert_eq!(bytes.as_slice(), &reader.buf[..bytes.len()]);
    let mut stream = Box::pin(netperf_chunks(reader.clone()));

    let chunk = stream.next().await.unwrap();
    assert_eq!(chunk.data.as_ref(), reader.buf.as_slice());
    assert_eq!(reader.bytes_sent.load(Ordering::SeqCst), (bytes.len() + reader.buf.len()) as u64);
    reader.eof.cancel();
    assert_eq!(adapter.read(&mut bytes).unwrap(), 0);
    assert!(stream.next().await.is_none());
    xioutil::IoCloser::close(&mut adapter).unwrap();
}
