//! A node and a peer on loopback: the node is the test server with its internode surface (storage, peer, bootstrap and lock
//! servers, and the two grid routes) served on a port, the peer is a pair of grid managers that dial it with the clients of the
//! product over them. Calls travel the way a node of a cluster sends them, so the registrations of the handlers and their
//! HTTP half are exercised as the boot wires them.
use super::server::{TestServer, free_port};
use crate::cmd::{node, serve};
use crate::cmd::grid::{grid_context_dialer, grid_tls_config, init_global_grid, init_global_lock_grid};
use crate::cmd::peer_rest_server::register_peer_rest_handlers;
use crate::cmd::routers::internode_surface;
use crate::cmd::storage_rest_server::{register_storage_rest_handlers, validate_storage_request_token};
use s3lite_config::internal::config::drive;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::hubs::iam::IamLifecycle;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::storage_rest_client::{StorageRESTClient, new_storage_rest_client};
use s3lite_rpc_client::env::internode_transport;
use s3lite_services::cmd::{
    AppState, BucketMetadataRegistry, BucketQuotaQueries, SiteReplicationStartup,
    TierConfigReloading, host, new_cached_auth_token, pools, rpc_host,
};
use s3lite_types::cmd::endpoint;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_services::cmd::ReaderPtr as _;
use s3lite_services::cmd::ReqInfoPtr as _;
use s3lite_services::cmd::Store as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use crate::internal::grid;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use s3lite_rpc_client::RpcClientHost;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::sync::Arc;
use std::time::Duration;

/// The drives of the node the peer reaches: the endpoint of a drive as the peer names it.
pub(super) struct Rig {
    pub node: TestServer,
    /// `http://127.0.0.1:<port>`: how the grid names the node.
    pub grid_host: String,
    pub peer_grid: Arc<grid::Manager>,
    pub host: Arc<PeerHost>,
    server: Arc<xhttp::Server>,
}

/// What the clients of the peer ask of their process: the transport, the token of the node and the two grids.
pub(super) struct PeerHost {
    app: &'static AppState,
    grid: Arc<grid::Manager>,
    lock_grid: Arc<grid::Manager>,
}

impl RpcClientHost for PeerHost {
    fn internode_transport(&self) -> Option<Arc<dyn xhttp::RoundTripper>> {
        Some(xhttp::DEFAULT_TRANSPORT.clone())
    }

    fn cached_auth_token(&self) -> Box<dyn Fn() -> String + Send + Sync> {
        new_cached_auth_token(&self.app.iam)
    }

    fn grid(&self) -> Option<Arc<grid::Manager>> {
        Some(self.grid.clone())
    }

    fn lock_grid(&self) -> Option<Arc<grid::Manager>> {
        Some(self.lock_grid.clone())
    }

    fn is_dist_erasure(&self) -> bool {
        true
    }
}

/// The endpoints of two drives of the node at `address` and one drive on each of the other hosts.
fn cluster_pools(address: &str, others: &[&str]) -> EndpointServerPools {
    let mut arguments = vec![format!("http://{address}/rig-drive-1"), format!("http://{address}/rig-drive-2")];
    arguments.extend(others.iter().enumerate().map(|(index, host)| format!("{host}/rig-drive-{}", index + 3)));
    let layout = PoolDisksLayout { cmdline: arguments.join(" "), layout: vec![arguments] };
    let port = address.rsplit(':').next().expect("a port").to_string();
    create_server_endpoints(address, &[layout], false, &EndpointCtx { srv_port: port, ..EndpointCtx::default() }).expect("the endpoints of the cluster").0
}

/// Whether the node that is `local` dials the node that is `remote` (the grid has exactly one of two nodes dial).
fn dials(local: &str, remote: &str) -> bool {
    let forward = xxhash_rust::xxh3::xxh3_64(format!("{local}{remote}").as_bytes());
    let backward = xxhash_rust::xxh3::xxh3_64(format!("{remote}{local}").as_bytes());
    if forward == backward { local < remote } else { forward < backward }
}

/// A host of the grid that nobody serves (documentation address): the peer has a connection to it that never comes up.
pub(super) const UNREACHABLE_HOST: &str = "http://192.0.2.9:9000";

fn options(app: &'static AppState, (local, remote): (&str, &str), route_path: &str) -> grid::ManagerOptions {
    let auth_fn: grid::AuthFn = Arc::from(new_cached_auth_token(&app.iam));
    let dialer = if route_path == grid::ROUTE_LOCK_PATH {
        grid::connect_ws_with_route_path(Some(grid_context_dialer(app.host_ports())), auth_fn.clone(), grid_tls_config(app.host_ports()), route_path)
    } else {
        grid::connect_ws(Some(grid_context_dialer(app.host_ports())), auth_fn.clone(), grid_tls_config(app.host_ports()))
    };
    grid::ManagerOptions {
        dialer: Some(dialer),
        local: local.to_string(),
        hosts: vec![local.to_string(), remote.to_string(), UNREACHABLE_HOST.to_string()],
        auth_token: Some(Arc::new(move |token: &str| validate_storage_request_token(&app.iam, token))),
        auth_fn: Some(auth_fn),
        route_path: route_path.to_string(),
        ..Default::default()
    }
}

impl Rig {
    pub(super) async fn start(tag: &str) -> Rig {
        let node = TestServer::start(tag).await;
        let app = node.app;
        *app.iam.node_auth_token.write() = node.internode_token();
        let address = format!("127.0.0.1:{}", free_port());
        let grid_host = format!("http://{address}");
        let peer_name = (1..).map(|number| format!("http://192.0.2.{number}:9000")).filter(|name| name != UNREACHABLE_HOST).find(|name| dials(name, &grid_host)).expect("a name of a peer that dials");
        let ctx = Ctx::background();
        // The grids of the node are the ones the boot starts, over the endpoints of a cluster of this node and the peer.
        let pools = cluster_pools(&address, &[&peer_name, UNREACHABLE_HOST]);
        init_global_grid(app, &ctx, &pools).await.expect("the grid of the node");
        init_global_lock_grid(app, &ctx, &pools).await.expect("the lock grid of the node");
        app.infra.grid_start.cancel();
        app.infra.lock_grid_start.cancel();
        let surface = internode_surface(app, app.cells.rt.endpoints.read().clone());
        let mut server = xhttp::new_server(vec![address.clone()]);
        server.use_fallback(xhttp::not_found_fallback()).use_surfaces(vec![surface]).use_base_context(&GLOBAL_CONTEXT.clone());
        let server = Arc::new(server);
        let serve = server.initialize(&GLOBAL_CONTEXT, |address, error| panic!("cannot listen on {address}: {error}")).await.expect("listener");
        tokio::spawn(serve());

        let peer_managers: Vec<Arc<grid::Manager>> = [grid::ROUTE_PATH, grid::ROUTE_LOCK_PATH].iter().map(|route_path| grid::new_manager(ctx.clone(), options(app, (&peer_name, &grid_host), route_path)).expect("the grid of the peer")).collect();
        // A peer knows the streams it asks for, as every node registers the handlers of every call (the grid reads them on both sides).
        let _ = register_peer_rest_handlers(app, &peer_managers[0]);
        let _ = register_storage_rest_handlers(app, app.cells.rt.endpoints.read().clone(), &peer_managers[0]);
        let host = Arc::new(PeerHost { app, grid: peer_managers[0].clone(), lock_grid: peer_managers[1].clone() });
        let rig = Rig { node, grid_host, peer_grid: peer_managers[0].clone(), host, server };
        for manager in &peer_managers {
            let connection = manager.connection(&rig.grid_host).expect("the connection to the node");
            tokio::time::timeout(Duration::from_secs(20), connection.wait_for_connect(ctx.clone())).await.expect("the peer connects in twenty seconds").expect("the peer connects");
        }
        rig
    }

    /// The grid connection of the peer to the node.
    pub(super) fn connection(&self) -> Arc<grid::Connection> {
        self.peer_grid.connection(&self.grid_host).expect("the connection to the node")
    }

    /// The `host:port` of the node.
    pub(super) fn address(&self) -> &str {
        self.grid_host.trim_start_matches("http://")
    }

    /// The grid connection of the peer to the lock grid of the node.
    pub(super) fn lock_connection(&self) -> Arc<grid::Connection> {
        self.host.lock_grid.connection(&self.grid_host).expect("the lock connection to the node")
    }

    /// The client of the peer for the drive at `index` of the node, over the grid and HTTP of the node.
    pub(super) fn drive_client(&self, index: usize) -> StorageRESTClient {
        let drive = self.node.app.infra.drives.snapshot().into_iter().flatten().nth(index).expect("a drive of the node");
        let mut endpoint = drive.endpoint();
        endpoint.url.scheme = "http".to_string();
        endpoint.url.host = self.address().to_string();
        new_storage_rest_client(endpoint, false, &self.peer_grid, self.rpc_host()).expect("the client of a drive")
    }

    pub(super) fn rpc_host(&self) -> Arc<dyn RpcClientHost> {
        self.host.clone()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = self.server.shutdown();
    }
}
