//! How peer clients come to be: built for every other node of the pools, reaching the grid connection of their peer when
//! it first exists, and probing the peer's health on their own.
use crate::common::{FakeServer, Reply, dead_addr, rpc_host};
use s3lite_grid::internal::grid::{setup_test_grid, Manager};
use s3lite_kernel::domain::kernel::net::must_parse_host;
use s3lite_grid::internal::grid;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::cmd::peer_rest_client::{as_requester, new_peer_rest_client, new_peer_rest_clients};
use s3lite_rpc_client::env::internode_transport;
use s3lite_types::cmd::{HTTPRangeSpecMethods, endpoint};
use base64::Engine as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::Type as _;
use s3lite_rpc_client::RpcClientHost;
use s3lite_types::cmd::{new_endpoint, EndpointServerPools, Endpoints, PoolEndpoints};
use std::sync::Arc;

struct Host {
    tls: bool,
    dist: bool,
    grid: Option<Arc<Manager>>,
}

impl RpcClientHost for Host {
    fn is_tls(&self) -> bool {
        self.tls
    }
    fn is_dist_erasure(&self) -> bool {
        self.dist
    }
    fn grid(&self) -> Option<Arc<Manager>> {
        self.grid.clone()
    }
    fn internode_transport(&self) -> Option<Arc<dyn s3lite_http::internal::http::RoundTripper>> {
        rpc_host().internode_transport()
    }
}

fn pools(local: Option<usize>) -> EndpointServerPools {
    let endpoints = (1..=3)
        .map(|n| {
            let mut endpoint = new_endpoint(&format!("http://node{n}:9000/data")).unwrap();
            endpoint.is_local = local == Some(n);
            endpoint
        })
        .collect();
    EndpointServerPools(vec![PoolEndpoints { endpoints: Endpoints(endpoints), set_count: 1, drives_per_set: 3, ..Default::default() }])
}

#[tokio::test]
async fn clients_are_made_for_every_peer_but_this_node_and_only_in_a_distributed_setup() {
    let single = Arc::new(Host { tls: false, dist: false, grid: None });
    let (remote, all) = new_peer_rest_clients(&pools(Some(1)), single);
    assert!(remote.is_empty() && all.is_empty());

    let host = Arc::new(Host { tls: true, dist: true, grid: None });
    let (remote, all) = new_peer_rest_clients(&pools(Some(2)), host.clone());
    assert_eq!(remote.iter().map(|client| client.host.string()).collect::<Vec<_>>(), vec!["node1:9000", "node3:9000"]);
    assert_eq!(all.len(), 3);
    assert!(all[1].is_none(), "this node has no client of its own");
    assert_eq!(all[0].as_ref().unwrap().grid_host, "http://node1:9000");

    // no endpoint of this node among them: every peer is remote and the oddity is logged, not fatal
    let (remote, all) = new_peer_rest_clients(&pools(None), host);
    assert_eq!((remote.len(), all.len()), (3, 3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_grid_connection_of_a_peer_is_looked_up_when_it_is_first_used_and_then_remembered() {
    let grid = setup_test_grid(2).await.unwrap();
    let peer = must_parse_host("node9:9000");
    let with_grid = |grid_host: &str, manager: Option<Arc<Manager>>| new_peer_rest_client(&peer, grid_host, Arc::new(Host { tls: false, dist: true, grid: manager }));

    // no grid host known, no grid yet, a grid host the grid does not know: no connection
    assert!((with_grid("", Some(grid.managers[0].clone())).grid_conn)().is_none());
    assert!((with_grid(&grid.hosts[1], None).grid_conn)().is_none());
    assert!((with_grid("http://nobody:1", Some(grid.managers[0].clone())).grid_conn)().is_none());

    // a known one, found again without asking the grid
    let client = with_grid(&grid.hosts[1], Some(grid.managers[0].clone()));
    let first = (client.grid_conn)().expect("the connection of the peer");
    let second = (client.grid_conn)().expect("remembered");
    assert!(Arc::ptr_eq(&first, &second));
    assert!(as_requester(&Some(first.clone())).is_some() && as_requester(&None).is_none());
    grid.cleanup();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_health_probe_of_a_peer_client_tells_a_reachable_peer_from_a_dead_one() {
    let alive = FakeServer::start(|_| Reply::ok(b"")).await;
    let broken = FakeServer::start(|_| Reply::status(500, "broken")).await;
    let dead = dead_addr();
    for (address, healthy) in [(alive.host(), true), (broken.host(), true), (dead.to_string(), false)] {
        let client = new_peer_rest_client(&must_parse_host(&address), "", rpc_host());
        let probe = client.rest_client.health_check_fn.clone().expect("a peer client probes its peer");
        assert_eq!(probe().await, healthy, "{address}");
    }
}
