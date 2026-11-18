//! A node and a peer on loopback: the node is the test server with its internode surface (storage, peer, bootstrap and lock
//! servers, and the two grid routes) served on a port, the peer is a pair of grid managers that dial it with the clients of the
//! product over them. Calls travel the way a node of a cluster sends them, so the registrations of the handlers and their
//! HTTP half are exercised as the boot wires them.
use super::server::TestServer;
use crate::cmd::*;
use crate::internal::grid;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use s3lite_rpc_client::RpcClientHost;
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

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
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
        grid::connect_ws_with_route_path(Some(grid_context_dialer(app)), auth_fn.clone(), grid_tls_config(app), route_path)
    } else {
        grid::connect_ws(Some(grid_context_dialer(app)), auth_fn.clone(), grid_tls_config(app))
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
        for (route_path, store) in [(grid::ROUTE_PATH, &app.infra.grid), (grid::ROUTE_LOCK_PATH, &app.infra.lock_grid)] {
            store.store(Some(grid::new_manager(ctx.clone(), options(app, (&grid_host, &peer_name), route_path)).expect("the grid of the node")));
        }
        let surface = internode_surface(app, app.rt.endpoints.read().clone());
        let mut server = xhttp::new_server(vec![address.clone()]);
        server.use_fallback(xhttp::not_found_fallback()).use_surfaces(vec![surface]).use_base_context(&GLOBAL_CONTEXT.clone());
        let server = Arc::new(server);
        let serve = server.initialize(&GLOBAL_CONTEXT, |address, error| panic!("cannot listen on {address}: {error}")).await.expect("listener");
        tokio::spawn(serve());

        let peer_managers: Vec<Arc<grid::Manager>> = [grid::ROUTE_PATH, grid::ROUTE_LOCK_PATH].iter().map(|route_path| grid::new_manager(ctx.clone(), options(app, (&peer_name, &grid_host), route_path)).expect("the grid of the peer")).collect();
        // A peer knows the streams it asks for, as every node registers the handlers of every call (the grid reads them on both sides).
        let _ = register_peer_rest_handlers(app, &peer_managers[0]);
        let _ = register_storage_rest_handlers(app, app.rt.endpoints.read().clone(), &peer_managers[0]);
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
