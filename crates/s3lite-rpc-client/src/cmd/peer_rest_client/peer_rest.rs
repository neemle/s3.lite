use s3lite_urlkit as url;
use crate::internal::http as xhttp;
use crate::internal::ioutil as xioutil;
use crate::pkg::net as xnet;
use s3lite_types::cmd::{BucketInfo, BucketStats, BucketStatsMap, StorageInfo, VolInfo};
use s3lite_types::cmd::bucket_options::BucketOptions;
use std::sync::{Arc, LazyLock};
use crate::internal::{grid, logger, rest};
use crate::internal::bucket::bandwidth;
use crate::{admin_types, gob};
use crate::cmd::storage_rest_client::{is_network_error, wait_for_http_response};
use crate::env::{RpcClientHost, internode_transport};
use crate::logging::{bug_log_if, peers_log_if};
use s3lite_rpc_proto::cmd::{
    PEER_RESTURL, PEER_REST_BUCKET, PEER_REST_BUCKETS, PEER_REST_DURATION, PEER_REST_GROUP,
    PEER_REST_IS_GROUP, PEER_REST_LOG_MASK, PEER_REST_METHOD_COMMIT_BINARY,
    PEER_REST_METHOD_DEV_NULL, PEER_REST_METHOD_DOWNLOAD_PROFILING_DATA,
    PEER_REST_METHOD_DRIVE_SPEED_TEST, PEER_REST_METHOD_GET_REPLICATION_MRF,
    PEER_REST_METHOD_HEALTH, PEER_REST_METHOD_NETPERF, PEER_REST_METHOD_START_PROFILING,
    PEER_REST_METHOD_VERIFY_BINARY, PEER_REST_METRICS, PEER_REST_PATH, PEER_REST_POLICY,
    PEER_REST_PROFILER, PEER_REST_RELEASE_INFO, PEER_REST_SHA256_SUM, PEER_REST_START_REBALANCE,
    PEER_REST_UPLOAD_ID, PEER_REST_USER, PEER_REST_USER_OR_GROUP, PEER_REST_USER_TEMP,
    PEER_REST_USER_TYPE,
};
use anyhow::anyhow;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use s3lite_time::Timestamp;
use s3lite_types::reloc::iam::IAMUserType;
use crate::prelude::Result;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use std::time::Duration;
use tokio::sync::mpsc;
use s3lite_kernel::domain::kernel::gojson;
use crate::cmd::peer_rest_client::constants::CONSOLE_LOG_RPC;
use crate::cmd::peer_rest_client::peer_rest_client::PeerRESTClient;

// Go stdlib errors: Is
 // encoding/gob

 // encoding/json

// grid::Connection as the Requester / Streamer the grid handlers take (nil connection => None).
pub fn as_requester(conn: &Option<Arc<grid::Connection>>) -> Option<&dyn grid::Requester> {
    conn.as_ref().map(|connection| &**connection as &dyn grid::Requester)
}

pub(crate) fn as_streamer(conn: &Option<Arc<grid::Connection>>) -> Option<&dyn grid::Streamer> {
    conn.as_ref().map(|connection| &**connection as &dyn grid::Streamer)
}

// The health probe of a peer: the health call of a separate client (to avoid recursive calls), cut off after `timeout`.
fn peer_health_check(
    rest_url: &::url::Url,
    host: &dyn RpcClientHost,
    timeout: std::time::Duration,
) -> Arc<dyn Fn() -> futures::future::BoxFuture<'static, bool> + Send + Sync> {
    let mut health_client = rest::new_client(rest_url, internode_transport(host), Some(Arc::from(host.cached_auth_token())));
    health_client.no_metrics = true;
    let health_client = Arc::new(health_client);
    Arc::new(move || -> futures::future::BoxFuture<'static, bool> {
        let hc = health_client.clone();
        Box::pin(async move {
            let ctx = Ctx::background().with_timeout(timeout);
            let _defer = scopeguard::guard((), |_| ctx.cancel());
            let (resp_body, error) = match hc.call(&ctx.to_token(), rest::RestCall::new(PEER_REST_METHOD_HEALTH, &HashMap::new())).await {
                Ok(body) => (Some(body), None),
                Err(error) => (None, Some(error)),
            };
            xhttp::drain_body(resp_body.map(|body| body as Box<dyn xioutil::IoReadCloser>));
            !is_network_error(error.as_ref())
        })
    })
}

// The grid connection of a peer, looked up on first use: when the peer client is created the grid connection is likely
// not yet initialized (nil until then).
fn lazy_grid_conn(peer_str: String, grid_host: String, host: Arc<dyn RpcClientHost>) -> Box<dyn Fn() -> Option<Arc<grid::Connection>> + Send + Sync> {
    let cached: arc_swap::ArcSwapOption<grid::Connection> = arc_swap::ArcSwapOption::const_empty();
    Box::new(move || {
        if grid_host == "" {
            bug_log_if(&Ctx::background(), Some(&anyhow!("gridHost is empty for peer {peer_str}")), &[&(peer_str.clone() + ":gridHost")]);
            return None;
        }
        let gc = cached.load_full();
        if gc.is_some() {
            return gc;
        }
        let gc = host.grid()?.connection(&grid_host);
        if gc.is_none() {
            bug_log_if(&Ctx::background(), Some(&anyhow!("gridHost {grid_host:?} not found for peer {peer_str}")), &[&(peer_str.clone() + ":gridHost")]);
            return None;
        }
        cached.store(gc.clone());
        gc
    })
}

// Returns a peer rest client.
pub fn new_peer_rest_client(peer: &xnet::Host, grid_host: &str, host: Arc<dyn RpcClientHost>) -> PeerRESTClient {
    let scheme = if host.is_tls() { "https" } else { "http" };
    let server_url = url::URL {
        scheme: scheme.to_string(),
        host: peer.string(),
        path: PEER_REST_PATH.to_string(),
        ..Default::default()
    };

    let rest_url = ::url::Url::parse(&server_url.string()).expect("valid peer URL");
    let mut rest_client = rest::new_client(&rest_url, internode_transport(host.as_ref()), Some(Arc::from(host.cached_auth_token())));
    // Construct a new health function.
    rest_client.health_check_fn = Some(peer_health_check(&rest_url, host.as_ref(), rest_client.health_check_timeout));
    PeerRESTClient {
        host: peer.clone(),
        rest_client: Arc::new(rest_client),
        grid_host: grid_host.to_string(),
        grid_conn: lazy_grid_conn(peer.string(), grid_host.to_string(), host),
    }
}

// After a stream ended: false when the context is done, else (there was error in the REST request) the retry comes after
// sometime as probably the peer is down.
pub(super) async fn pause_before_retry(ctx: &grid::Ctx) -> bool {
    if ctx.is_cancelled() {
        return false;
    }
    tokio::time::sleep(Duration::from_secs(5)).await;
    true
}

// A trace frame goes to the receiver; a slow receiver does not block, the buffer is just recycled.
pub(super) fn forward_trace_frame(trace_ch: &mpsc::Sender<Vec<u8>>, bytes: Vec<u8>) {
    if let Err(mpsc::error::TrySendError::Full(bytes) | mpsc::error::TrySendError::Closed(bytes)) = trace_ch.try_send(bytes) {
        grid::put_byte_buffer(bytes);
    }
}

// A console log frame goes to the receiver; a slow receiver does not block, the response is just recycled.
pub(super) fn forward_log_frame(log_ch: &mpsc::Sender<Vec<u8>>, mut bytes: grid::Bytes) {
    let data = bytes.0.take().unwrap_or_default();
    if log_ch.try_send(data).is_err() {
        CONSOLE_LOG_RPC.put_response(bytes);
    }
}

// newPeerRestClients creates new peer clients.
// The two slices will point to the same clients,
// but 'all' will contain nil entry for local client.
// The 'all' slice will be in the same order across the cluster.
pub fn new_peer_rest_clients(endpoints: &EndpointServerPools, rpc: Arc<dyn RpcClientHost>) -> (Vec<Arc<PeerRESTClient>>, Vec<Option<Arc<PeerRESTClient>>>) {
    if !rpc.is_dist_erasure() {
        // Only useful in distributed setups
        return (Vec::new(), Vec::new());
    }

    let hosts = endpoints.hosts_sorted(&rpc.srv_port());
    let mut remote: Vec<Arc<PeerRESTClient>> = Vec::with_capacity(hosts.len());
    let mut all: Vec<Option<Arc<PeerRESTClient>>> = (0..hosts.len()).map(|_| None).collect();
    for (i, host) in hosts.iter().enumerate() {
        if host.is_none() {
            continue;
        }
        let host = host.as_ref().unwrap();
        all[i] = Some(Arc::new(new_peer_rest_client(host, &endpoints.find_grid_hosts_from_peer(Some(host)), rpc.clone())));
        remote.push(all[i].clone().unwrap());
    }
    if all.len() != remote.len() + 1 {
        peers_log_if(&Ctx::background(), Some(&anyhow!("Expected number of all hosts ({}) to be remote +1 ({})", all.len(), remote.len())), &[logger::WARNING_KIND]);
    }
    (remote, all)
}

// peerWaitForHTTPResponse feeds the (buffered) peer response body through waitForHTTPResponse and
// returns the payload bytes that follow the filler bytes.
pub async fn peer_wait_for_http_response(resp_body: &mut Box<dyn xioutil::IoReadCloser + Send>) -> Result<Vec<u8>> {
    let mut buffer: Vec<u8> = Vec::new();
    s3lite_rt::blocking(|| std::io::Read::read_to_end(&mut **resp_body, &mut buffer))?;
    let mut response = wait_for_http_response(Box::new(std::io::Cursor::new(buffer))).await?;
    let mut out: Vec<u8> = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut response, &mut out).await?;
    Ok(out)
}
