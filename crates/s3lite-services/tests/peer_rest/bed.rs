//! Two grid managers on loopback and the peer client of the product that reaches the second one.
use s3lite_ctx::Ctx;
use s3lite_grid::internal::grid::{self, TestGrid, setup_test_grid};
use s3lite_kernel::domain::kernel::net::must_parse_host;
use s3lite_rpc_client::RpcClientHost;
use s3lite_services::cmd::{PeerRESTClient, new_peer_rest_client};
use std::sync::Arc;

struct Host(Arc<grid::Manager>);

impl RpcClientHost for Host {
    fn grid(&self) -> Option<Arc<grid::Manager>> {
        Some(self.0.clone())
    }
}

pub struct Bed {
    pub grid: TestGrid,
    pub client: PeerRESTClient,
}

impl Bed {
    /// `self.peer()` is the manager the client talks to: register the answers on it.
    pub fn peer(&self) -> &Arc<grid::Manager> {
        &self.grid.managers[1]
    }
}

struct NoGrid;

impl RpcClientHost for NoGrid {}

/// A client of the same peer whose host has no grid at all (the grid of a node that has not started).
pub fn client_without_grid(bed: &Bed) -> PeerRESTClient {
    new_peer_rest_client(&must_parse_host(bed.grid.hosts[1].trim_start_matches("http://")), &bed.grid.hosts[1], Arc::new(NoGrid))
}

pub async fn start() -> Bed {
    let grid = setup_test_grid(2).await.expect("a grid of two managers");
    let host = must_parse_host(grid.hosts[1].trim_start_matches("http://"));
    let client = new_peer_rest_client(&host, &grid.hosts[1], Arc::new(Host(grid.managers[0].clone())));
    let connection = grid.managers[0].connection(&grid.hosts[1]).expect("the connection to the peer");
    connection.wait_for_connect(Ctx::background()).await.expect("the peer answers");
    Bed { grid, client }
}

/// A second client of the same peer, shared the way the listing code holds it.
pub fn shared_client(bed: &Bed) -> Arc<PeerRESTClient> {
    let host = must_parse_host(bed.grid.hosts[1].trim_start_matches("http://"));
    Arc::new(new_peer_rest_client(&host, &bed.grid.hosts[1], Arc::new(Host(bed.grid.managers[0].clone()))))
}

/// The host of a node whose grid has not started.
pub fn host_without_grid() -> Arc<dyn RpcClientHost> {
    Arc::new(NoGrid)
}
