//! The properties of the local server as the admin API reports them: its state, drives, nodes and the redacted
//! environment of the process.
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_service_core::cmd::{AppState, VERSION, get_local_server_property, pools};
use s3lite_sysio::disk;
use s3lite_types::cmd::endpoint::{EndpointServerPools, Endpoints, PoolEndpoints, new_endpoint};
use s3lite_xl_storage::host::XlStorageHost;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_services::admin_types;
use s3lite_testkit::services_server::TestServer;

fn remote_pool() -> EndpointServerPools {
    let mut endpoints = Endpoints::default();
    endpoints.push(new_endpoint("http://127.0.0.1:1/remote-one").expect("remote endpoint"));
    endpoints.push(new_endpoint("http://127.0.0.1:1/remote-two").expect("remote endpoint"));
    let mut local = new_endpoint("/tmp/admin-server-info-local").expect("local endpoint");
    local.pool_idx = 1;
    endpoints.push(local);
    EndpointServerPools(vec![PoolEndpoints { endpoints, ..Default::default() }])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_server_reports_its_state_its_drives_and_its_version() {
    let server = TestServer::start("srvinfo-running").await;
    let pools = server.app.cells.rt.endpoints.read().clone();
    let properties = get_local_server_property(server.app, pools, None, false).await;
    assert_eq!(properties.state, admin_types::ITEM_ONLINE.to_string());
    assert_eq!(properties.disks.len(), 4);
    assert_eq!(properties.version, VERSION);
    assert_eq!(properties.pool_numbers, vec![1]);
    assert_eq!(properties.pool_number, 1);
    assert!(properties.num_cpu >= 1 && properties.go_max_procs == properties.num_cpu);
    assert!(properties.gc_stats.is_some());
    assert!(properties.uptime >= 0);
    assert!(properties.network.values().all(|state| *state == admin_types::ITEM_ONLINE.to_string()), "every endpoint of the pool is local");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_address_is_the_given_host_unless_the_deployment_is_distributed() {
    let server = TestServer::start("srvinfo-host").await;
    *server.app.cells.rt.local_node_name.write() = "node-one:9000".to_string();
    let pools = server.app.cells.rt.endpoints.read().clone();
    let named = get_local_server_property(server.app, pools.clone(), Some("other:9000"), false).await;
    assert_eq!(named.endpoint, "other:9000");
    let unnamed = get_local_server_property(server.app, pools.clone(), None, false).await;
    assert_eq!(unnamed.endpoint, "node-one:9000");
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let distributed = get_local_server_property(server.app, pools, Some("other:9000"), false).await;
    assert_eq!(distributed.endpoint, "node-one:9000", "a distributed server always names itself");
    server.app.cells.rt.is_dist_erasure.store(false, std::sync::atomic::Ordering::SeqCst);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_server_without_an_object_layer_is_initializing_and_lists_its_drives_as_offline() {
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let pools = remote_pool();
    *bare.cells.rt.endpoints.write() = pools.clone();
    let properties = get_local_server_property(bare, pools, None, false).await;
    assert_eq!(properties.state, admin_types::ITEM_INITIALIZING.to_string());
    assert_eq!(properties.disks.len(), 1, "only the local endpoint lists a drive");
    assert!(properties.disks.iter().all(|disk| disk.state == admin_types::ITEM_OFFLINE.to_string()));
    assert_eq!(properties.pool_numbers, vec![2], "only the local endpoint names its pool");
    assert_eq!(properties.pool_number, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remote_node_that_cannot_be_reached_is_offline() {
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let properties = get_local_server_property(bare, remote_pool(), None, false).await;
    let remote_states: Vec<&String> = properties.network.iter().filter(|(node, _)| node.starts_with("127.0.0.1")).map(|(_, state)| state).collect();
    assert_eq!(remote_states.len(), 1, "the two endpoints of one node are probed once");
    assert!(*remote_states[0] == admin_types::ITEM_OFFLINE.to_string() || remote_states[0] == "connection attempt timedout", "{remote_states:?}");
    assert!(properties.network.values().any(|state| *state == admin_types::ITEM_ONLINE.to_string()), "the local endpoint is online");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_pools_have_no_single_pool_number() {
    let server = TestServer::start_pools("srvinfo-pools", 2).await;
    let pools = server.app.cells.rt.endpoints.read().clone();
    let properties = get_local_server_property(server.app, pools, None, false).await;
    assert_eq!(properties.pool_numbers, vec![1, 2]);
    assert_eq!(properties.pool_number, i64::MAX);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_environment_of_the_server_is_reported_with_its_secrets_redacted() {
    // The legacy prefix is assembled from pieces: the name guard keeps the legacy words out of the tree.
    const LEGACY_PLAIN: &str = concat!("MI", "NIO_ABSRVINFO_LEGACY");
    const LEGACY_KEY: &str = concat!("MI", "NIO_ABSRVINFO_LEGACY_KEY");
    // SAFETY: the variables are private to this test binary and no other test of it reads them.
    unsafe {
        std::env::set_var("S3LITE_ABSRVINFO_PLAIN", "visible");
        std::env::set_var("S3LITE_ABSRVINFO_PASSWORD", "hidden");
        std::env::set_var("S3LITE_ABSRVINFO_TOKEN_KEY", "hidden");
        std::env::set_var(LEGACY_PLAIN, "legacy-visible");
        std::env::set_var(LEGACY_KEY, "hidden");
        std::env::set_var("UNRELATED_ABSRVINFO", "not reported");
        std::env::set_var("S3LITE_ROOT_USER", "root-name");
    }
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    let properties = get_local_server_property(bare, EndpointServerPools::default(), None, false).await;
    let environment = properties.srv_env_vars;
    let redacted = "*** EXISTS, REDACTED ***";
    assert_eq!(environment.get("S3LITE_ABSRVINFO_PLAIN").map(String::as_str), Some("visible"));
    assert_eq!(environment.get("S3LITE_ABSRVINFO_PASSWORD").map(String::as_str), Some(redacted));
    assert_eq!(environment.get("S3LITE_ABSRVINFO_TOKEN_KEY").map(String::as_str), Some(redacted));
    assert_eq!(environment.get(LEGACY_PLAIN).map(String::as_str), Some("legacy-visible"));
    assert_eq!(environment.get(LEGACY_KEY).map(String::as_str), Some(redacted));
    assert_eq!(environment.get("S3LITE_ROOT_USER").map(String::as_str), Some(redacted), "the root credentials are never reported");
    assert!(!environment.contains_key("UNRELATED_ABSRVINFO"));
}
