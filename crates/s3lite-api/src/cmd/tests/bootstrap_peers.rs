//! The start-up check of a node against its peers: the clients it makes for the hosts of the other nodes, what a client says
//! of its peer, and how long the verification keeps asking.
use crate::cmd::cluster;
use crate::cmd::bootstrap_peer_server::{
    BootstrapRESTClient, get_server_system_cfg, new_bootstrap_rest_clients,
    verify_server_system_config,
};
use crate::cmd::grid::{init_global_grid, init_global_lock_grid};
use crate::cmd::routers::{configure_surfaces, internode_surface};
use s3lite_config::internal::config;
use s3lite_crypto::internal::crypto::Type;
use s3lite_erasure::env::EngineHost;
use s3lite_metacache::host::MetacacheHost;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_services::cmd::{AppState, AuthPorts, IamStoreSlots, TierConfigEditing, pools};
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::endpoint::EndpointServerPools;
use s3lite_xl_storage::host::XlStorageHost;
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
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{EndpointCtx, create_server_endpoints};
use s3lite_types::reloc::layout::PoolDisksLayout;
use std::time::Duration;

/// Two drives of this node and one drive on each of two other nodes.
fn four_node_pools(tag: &str) -> EndpointServerPools {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().subsec_nanos();
    let local = |drive: usize| format!("http://127.0.0.1:9000{}", std::env::temp_dir().join(format!("s3lite-peers-{tag}-{}-{nanos}-{drive}", std::process::id())).display());
    let arguments = vec![local(0), local(1), "http://192.0.2.1:9000/data".to_string(), "http://192.0.2.2:9000/data".to_string()];
    let layout = PoolDisksLayout { cmdline: arguments.join(" "), layout: vec![arguments] };
    create_server_endpoints("127.0.0.1:9000", &[layout], false, &EndpointCtx::default()).expect("endpoints").0
}

async fn node_with_grid(tag: &str) -> (&'static AppState, EndpointServerPools, std::sync::Arc<grid::Manager>) {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let pools = four_node_pools(tag);
    *app.cells.rt.endpoints.write() = pools.clone();
    init_global_grid(app, &Ctx::background(), &pools).await.expect("grid");
    let manager = app.infra.grid.load_full().expect("the grid manager");
    (app, pools, manager)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_is_made_for_every_other_host_once() {
    let (_app, pools, manager) = node_with_grid("clients").await;
    let clients = new_bootstrap_rest_clients(&pools, &manager);
    let mut names: Vec<String> = clients.iter().map(BootstrapRESTClient::string).collect();
    names.sort();
    assert_eq!(names.len(), 2);
    assert!(names[0].contains("192.0.2.1") && names[1].contains("192.0.2.2"), "{names:?}");
    assert_eq!(clients[0].to_string(), clients[0].string());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_cannot_be_reached_fails_the_verification_of_its_client() {
    let (app, pools, manager) = node_with_grid("verify").await;
    let clients = new_bootstrap_rest_clients(&pools, &manager);
    let config = get_server_system_cfg(&pools, &app.cells.rt.sys_dirs(), app.cells.rt.meta_prefix());
    let ctx = Ctx::background().with_timeout(Duration::from_millis(300));
    let verified = clients[0].verify(app, &ctx, &config).await;
    assert!(verified.is_err(), "the grid is not connected to the peer");
}

#[tokio::test(start_paused = true)]
async fn the_verification_keeps_asking_until_half_of_the_peers_answer_or_it_is_stopped() {
    let (app, pools, manager) = node_with_grid("rounds").await;
    let ctx = Ctx::background().with_timeout(Duration::from_secs(10));
    let result = verify_server_system_config(app, &ctx, &pools, &manager).await;
    let error = result.expect_err("no peer answers");
    assert!(error.to_string().to_lowercase().contains("deadline") || error.to_string().to_lowercase().contains("cancel"), "{error}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_surfaces_of_a_node_are_the_probes_sts_and_the_management_api_and_in_a_cluster_the_internode_servers() {
    let (app, pools, _manager) = node_with_grid("surfaces").await;
    init_global_lock_grid(app, &Ctx::background(), &pools).await.expect("lock grid");
    let (surfaces, management) = configure_surfaces(app, pools.clone());
    assert_eq!(surfaces.iter().map(|surface| surface.name).collect::<Vec<_>>(), ["health", "metrics", "sts"]);
    assert_eq!(management.iter().map(|surface| surface.name).collect::<Vec<_>>(), ["admin"]);
    let claims = |surface: &crate::internal::http::Surface, method: &str, path: &str| surface.claims(&http::Method::from_bytes(method.as_bytes()).unwrap(), &path.parse().unwrap(), &http::HeaderMap::new());
    assert!(claims(&management[0], "GET", "/api/v1/info"));
    assert!(!claims(&management[0], "GET", "/bucket/object"));
    assert!(claims(&surfaces[0], "GET", "/minio/health/live"));

    app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let (cluster, _) = configure_surfaces(app, pools);
    let internode = cluster.iter().find(|surface| surface.name == "internode").expect("the internode surface of a cluster");
    assert!(claims(internode, "POST", "/minio/storage/some/drive/v63/health"));
    assert!(claims(internode, "POST", "/minio/peer/v39/health"));
    assert!(claims(internode, "GET", "/minio/grid/v1"));
    assert!(app.infra.lock_server.is_some(), "the lock server is registered");
}

#[tokio::test(flavor = "multi_thread")]
#[should_panic(expected = "grid is started before the internode surface")]
async fn an_internode_surface_without_the_grid_is_a_boot_that_went_wrong() {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let _ = internode_surface(app, EndpointServerPools::default());
}
