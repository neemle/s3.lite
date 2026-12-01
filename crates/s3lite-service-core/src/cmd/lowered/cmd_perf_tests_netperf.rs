//! Items lowered out of `cmd/perf_tests/part_02_netperf` so that the crates form a DAG (services split, phase A).

use crate::cmd::HostPorts;
use crate::cmd::InfraState;
use crate::cmd::ReplState;
use crate::cmd::AppState;
use std::sync::Arc;
use std::time::Duration;
use crate::cmd::{NetPerfRX, NetperfReader, PeerRESTClient, SiteClient};
use anyhow::Result;
use crate::cmd::context_canceled;
use std::io::Read;
use std::sync::atomic::Ordering;
use s3lite_ctx::Ctx;
use s3lite_admin_types as admin_types;
use s3lite_kernel::internal::ioutil as xioutil;

/// Streams random data to the peer's DevNull call until the reader ends.
async fn send_to_peer(peer: Arc<PeerRESTClient>, ctx: Ctx, reader: Arc<NetperfReader>, errors: Arc<parking_lot::Mutex<String>>) {
    let sent = peer.dev_null(&ctx, s3lite_http::internal::rest::RequestBody::Reader(Box::new(NetperfArcReader(reader)))).await;
    let _ = sent.map_err(|error| {
        *errors.lock() = format!("error with {}: {}", peer.string(), error);
    });
}

/// The connections that stream random data to the peers of this node (their DevNull call) until the reader ends.
fn spawn_peer_senders(peer_clients: &[Arc<PeerRESTClient>], ctx: &Ctx, reader: &Arc<NetperfReader>, errors: &Arc<parking_lot::Mutex<String>>) -> Vec<tokio::task::JoinHandle<()>> {
    // For a large cluster it's enough to have 1 connection per peer to saturate the network.
    let connections_per_peer = 1 + 15 * usize::from(peer_clients.len() <= 16);
    let mut senders = Vec::new();
    for peer in peer_clients {
        for _ in 0..connections_per_peer {
            senders.push(tokio::spawn(send_to_peer(peer.clone(), ctx.clone(), reader.clone(), errors.clone())));
        }
    }
    senders
}

pub async fn netperf(app: &'static AppState, ctx: &Ctx, duration: Duration) -> admin_types::NetperfNodeResult {
    netperf_with_peers(&app.infra.net_perf_rx, app.notify.notification_sys.peer_clients(), ctx, duration).await
}

async fn netperf_with_peers(rx: &NetPerfRX, peers: &[Arc<PeerRESTClient>], ctx: &Ctx, duration: Duration) -> admin_types::NetperfNodeResult {
    let reader = NetperfReader::random();
    let errors: Arc<parking_lot::Mutex<String>> = Arc::new(parking_lot::Mutex::new(String::new()));
    let mut senders = spawn_peer_senders(peers, ctx, &reader, &errors);

    let finish = async {
        tokio::time::sleep(duration).await;
        reader.eof.cancel();
        for sender in &mut senders {
            let _ = sender.await;
        }
        while rx.active_connections() != 0 {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    tokio::select! {
        biased;
        _ = ctx.cancelled() => {
            reader.eof.cancel();
            for sender in &senders {
                sender.abort();
            }
            let error = ctx.cause_err().expect("a cancelled context has a cause");
            return admin_types::NetperfNodeResult { error: error.to_string(), ..Default::default() };
        }
        () = finish => {}
    }
    let (mut receiver, delta) = rx.sample();
    if delta < chrono::Duration::zero() {
        receiver = 0.0;
        *errors.lock() = "network disconnection issues detected".to_string();
    }

    rx.reset();
    let delta_secs = delta.num_nanoseconds().unwrap_or(0) as f64 / 1e9;
    admin_types::NetperfNodeResult {
        endpoint: String::new(),
        tx: (reader.bytes_sent.load(Ordering::SeqCst) as f64 / duration.as_secs_f64()) as u64,
        rx: (receiver / delta_secs) as u64,
        error: errors.lock().clone(),
        ..Default::default()
    }
}

/// What the connections to the other sites of a site netperf share.
#[derive(Clone)]
pub struct SiteSenders {
    pub app: &'static AppState,

    pub host: HostPorts<'static>,
    pub ctx: Ctx,
    pub duration: Duration,
    pub reader: Arc<NetperfReader>,
    pub errors: Arc<parking_lot::Mutex<String>>,
}

impl SiteSenders {
    /// One connection to `site`: it streams until the reader ends or the test is over.
    pub async fn run_connection(self, site: admin_types::PeerInfo) {
        let ctx = self.ctx.with_timeout(self.duration + Duration::from_secs(10));
        perf_dev_null(&self.app.repl, &ctx, &site, self.reader, &self.errors).await;
        ctx.cancel();
    }

    /// Starts `connections_per_site` connections to each of the sites, this one excluded.
    pub fn spawn(&self, sites: &[admin_types::PeerInfo], connections_per_site: usize) -> Vec<tokio::task::JoinHandle<()>> {
        let mut senders = Vec::new();
        // skip self
        for site in sites.iter().filter(|site| self.host.node.deployment_id() != site.deployment_id) {
            for _ in 0..connections_per_site {
                senders.push(tokio::spawn(self.clone().run_connection(site.clone())));
            }
        }
        senders
    }
}

/// Ends the senders, waits for the other sites to disconnect and returns what they sent to this node: the bytes and the
/// time they were counted over.
pub async fn stop_site_run(infra: &'static InfraState, ctx: &Ctx, reader: &NetperfReader, senders: Vec<tokio::task::JoinHandle<()>>) -> (f64, chrono::Duration) {
    reader.eof.cancel(); // xioutil.SafeClose(r.eof)
    for sender in senders {
        let _ = sender.await;
    }
    while infra.site_net_perf_rx.active_connections() != 0 && !context_canceled(ctx) {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let sample = infra.site_net_perf_rx.sample();
    infra.site_net_perf_rx.reset();
    sample
}

pub async fn site_netperf(app: &'static AppState, ctx: &Ctx, duration: Duration) -> admin_types::SiteNetPerfNodeResult {
    let cluster_infos = match app.repl.site_replication_sys.get_cluster_info().await {
        Err(error) => return admin_types::SiteNetPerfNodeResult { error: error.to_string(), ..Default::default() },
        Ok(cluster_infos) => cluster_infos,
    };
    site_netperf_with_cluster(app, ctx, duration, &cluster_infos).await
}

async fn site_netperf_with_cluster(
    app: &'static AppState,
    ctx: &Ctx,
    duration: Duration,
    cluster_infos: &admin_types::SiteReplicationInfo,
) -> admin_types::SiteNetPerfNodeResult {
    let reader = NetperfReader::random();
    // Scale the number of connections from 32 -> 4 from small to large clusters.
    // (A cluster that lists no site is measured as one site.)
    let sites = cluster_infos.sites.len().max(1);
    let connections_per_peer = 3 + (29 + sites - 1) / sites;

    let errors: Arc<parking_lot::Mutex<String>> = Arc::new(parking_lot::Mutex::new(String::new()));
    let senders = SiteSenders { host: app.host_ports(), app, ctx: ctx.clone(), duration, reader: reader.clone(), errors: errors.clone() }.spawn(&cluster_infos.sites, connections_per_peer);
    tokio::select! {
        biased;
        () = ctx.cancelled() => {
            reader.eof.cancel();
            for sender in senders {
                sender.abort();
            }
            let error = ctx.cause_err().expect("a cancelled context has a cause");
            return admin_types::SiteNetPerfNodeResult { error: error.to_string(), ..Default::default() };
        }
        () = tokio::time::sleep(duration) => {}
    }
    let (mut receiver, delta) = stop_site_run(&app.infra, ctx, &reader, senders).await;
    let mut error_text = errors.lock().clone();
    // If the first disconnected before the last connected, we likely had a network issue.
    if delta <= chrono::Duration::zero() {
        receiver = 0.0;
        error_text = "detected network disconnections, possibly an unstable network".to_string();
    }

    admin_types::SiteNetPerfNodeResult {
        endpoint: String::new(),
        tx: reader.bytes_sent.load(Ordering::SeqCst),
        tx_total_duration: duration,
        rx: receiver as u64,
        rx_total_duration: delta.to_std().unwrap_or_default(),
        error: error_text,
        total_conn: connections_per_peer as u64,
        ..Default::default()
    }
}

/// Streams random data to the site `peer` (its DevNull call, which counts and discards it) until the reader ends, the context
/// is done or the call fails; a failure is noted in `errors`.
pub async fn perf_dev_null(repl: &'static ReplState, ctx: &Ctx, peer: &admin_types::PeerInfo, reader: Arc<NetperfReader>, errors: &parking_lot::Mutex<String>) {
    perf_dev_null_with(ctx, peer, reader, errors, repl.site_replication_sys.get_site_client(&peer.deployment_id)).await;
}

pub(crate) async fn perf_dev_null_with<T>(
    ctx: &Ctx,
    peer: &admin_types::PeerInfo,
    reader: Arc<NetperfReader>,
    errors: &parking_lot::Mutex<String>,
    client: impl std::future::Future<Output = Result<SiteClient<T>>>,
) where
    T: tonic::client::GrpcService<tonic::body::Body> + Clone,
    T::Error: Into<tonic::codegen::StdError>,
    T::ResponseBody: tonic::codegen::Body<Data = bytes::Bytes> + Send + 'static,
    <T::ResponseBody as tonic::codegen::Body>::Error: Into<tonic::codegen::StdError> + Send,
{
    let sent = async {
        let client = client.await?;
        client.dev_null(netperf_chunks(reader)).await
    };
    let failure = tokio::select! {
        sent = sent => sent.err(),
        () = ctx.cancelled() => None,
    };
    if let Some(error) = failure {
        *errors.lock() = format!("error with {}: {error}", peer.name);
    }
}

/// The chunks of a reader: its buffer over and over (no copy) until it is at its end.
pub fn netperf_chunks(reader: Arc<NetperfReader>) -> impl futures::Stream<Item = s3lite_sitepb::pb::Chunk> + Send + 'static {
    let data = bytes::Bytes::from(reader.buf.clone());
    futures::stream::unfold((reader, data), |(reader, data)| async move {
        if reader.eof.is_cancelled() {
            return None;
        }
        reader.bytes_sent.fetch_add(data.len() as u64, Ordering::SeqCst);
        Some((s3lite_sitepb::pb::Chunk { data: data.clone() }, (reader, data)))
    })
}

// netperfArcReader - shared handle to a netperfReader usable as an io.ReadCloser request body.
pub struct NetperfArcReader(pub Arc<NetperfReader>);

impl Read for NetperfArcReader {
    fn read(&mut self, bytes: &mut [u8]) -> std::io::Result<usize> {
        NetperfReader::read_into(&self.0, bytes)
    }
}

impl xioutil::IoCloser for NetperfArcReader {
    fn close(&mut self) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "netperf_cancel_tests.rs"]
mod netperf_cancel_tests;

#[cfg(test)]
#[path = "cmd_perf_tests_netperf_tests.rs"]
mod cmd_perf_tests_netperf_tests;

#[cfg(test)]
#[path = "netperf_receive_tests.rs"]
mod netperf_receive_tests;
