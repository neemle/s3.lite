use std::sync::Arc;

use s3lite_ctx::Ctx;
use s3lite_dsync::{LockArgs, NetLocker};
use s3lite_grid::internal::grid::{Manager, ManagerOptions, new_manager};
use s3lite_ports::cmd::object_api_interface::{DeleteBucketOptions, MakeBucketOptions};
use s3lite_ports::cmd::storage_interface::StorageAPI;
use s3lite_ports::ports::storage::{FileSlice, StoragePath};
use s3lite_rpc_proto::cmd::{STORAGE_REST_METHOD_APPEND_FILE, STORAGE_REST_PREFIX, STORAGE_REST_VERSION};
use s3lite_types::cmd::bucket_options::BucketOptions;
use s3lite_types::cmd::endpoint::Node;
use s3lite_types::cmd::{EndpointServerPools, Endpoints, PoolEndpoints, StorageError, new_endpoint};

use super::rest_peer::in_memory_http_peer;
use crate::cmd::{
    LockRESTClient, as_requester, new_peer_rest_client, new_peer_rest_clients, new_peer_s3_client,
    new_storage_rest_client,
};
use crate::{DefaultRpcClientHost, RpcClientHost};

#[path = "storage_rest_tests.rs"]
mod storage_rest_tests;
#[path = "storage_response_tests.rs"]
mod storage_response_tests;

const LOCAL: &str = "http://node1.example.test:9000";
const REMOTE: &str = "http://node2.example.test:9000";

struct DisconnectedGrid {
    context: Ctx,
    manager: Arc<Manager>,
}

impl DisconnectedGrid {
    fn new() -> Self {
        let context = Ctx::background();
        let options = ManagerOptions {
            local: LOCAL.into(),
            hosts: vec![LOCAL.into(), REMOTE.into()],
            route_path: "/rpc-test".into(),
            dialer: Some(Arc::new(|_, _| {
                Box::pin(async { Err(anyhow::anyhow!("peer transport unavailable")) })
            })),
            auth_token: Some(Arc::new(|_| Ok(()))),
            auth_fn: Some(Arc::new(String::new)),
            ..Default::default()
        };
        let manager = new_manager(context.clone(), options).unwrap();
        Self { context, manager }
    }
}

impl Drop for DisconnectedGrid {
    fn drop(&mut self) {
        self.context.cancel();
    }
}

struct ClusterHost(Arc<Manager>);

impl RpcClientHost for ClusterHost {
    fn grid(&self) -> Option<Arc<Manager>> {
        Some(self.0.clone())
    }

    fn is_dist_erasure(&self) -> bool {
        true
    }
}

#[tokio::test]
async fn peer_construction_finds_and_caches_the_target_connection_without_dialing_a_real_peer() {
    let grid = DisconnectedGrid::new();
    let host: Arc<dyn RpcClientHost> = Arc::new(ClusterHost(grid.manager.clone()));
    let mut local = new_endpoint(&format!("{LOCAL}/drive-a")).unwrap();
    local.is_local = true;
    let remote = new_endpoint(&format!("{REMOTE}/drive-b")).unwrap();
    let pools = EndpointServerPools(vec![PoolEndpoints {
        endpoints: Endpoints(vec![local, remote.clone()]),
        ..Default::default()
    }]);
    let (peers, all) = new_peer_rest_clients(&pools, host.clone());
    assert_eq!(peers.len(), 1);
    assert_eq!(peers[0].host.string(), remote.host);
    assert_eq!(all.len(), 2);
    assert!(all[0].is_none());

    let first = (peers[0].grid_conn)();
    assert!(as_requester(&first).is_some());
    let reused = (peers[0].grid_conn)().unwrap();
    assert!(Arc::ptr_eq(&first.unwrap(), &reused));
    let endpoint = s3lite_kernel::domain::kernel::net::must_parse_host(&remote.host);
    let missing = new_peer_rest_client(&endpoint, "http://absent.example.test:9000", host);
    assert!((missing.grid_conn)().is_none());
}

#[tokio::test]
async fn peers_on_another_listening_port_do_not_replace_the_current_node() {
    let grid = DisconnectedGrid::new();
    let host: Arc<dyn RpcClientHost> = Arc::new(ClusterHost(grid.manager.clone()));
    let mut other_instance = new_endpoint("http://node1.example.test:9100/drive-a").unwrap();
    other_instance.is_local = true;
    let remote = new_endpoint(&format!("{REMOTE}/drive-b")).unwrap();
    let pools = EndpointServerPools(vec![PoolEndpoints {
        endpoints: Endpoints(vec![other_instance, remote]),
        ..Default::default()
    }]);
    let (peers, all) = new_peer_rest_clients(&pools, host);
    assert_eq!(peers.len(), 2);
    assert!(all.iter().all(Option::is_some));
    let other = &peers[0];
    assert_eq!(other.string(), "node1.example.test:9100");
    assert!(!other.is_online());
}

#[tokio::test]
async fn lock_calls_report_disconnection_through_the_net_locker_port() {
    let lock = LockRESTClient { connection: None };
    let locker: &dyn NetLocker = &lock;
    assert!(!locker.is_online());
    assert!(!locker.is_local());
    assert_eq!(locker.string(), "");
    locker.close().unwrap();
    let ctx = Ctx::background().to_token();
    for result in [
        locker.r_lock(ctx.clone(), LockArgs::default()).await,
        locker.lock_exclusive(ctx.clone(), LockArgs::default()).await,
        locker.r_unlock(ctx.clone(), LockArgs::default()).await,
        locker.unlock_exclusive(ctx.clone(), LockArgs::default()).await,
        locker.refresh(ctx.clone(), LockArgs::default()).await,
        locker.force_unlock(ctx, LockArgs::default()).await,
    ] {
        let error = result.unwrap_err();
        assert!(
            error.to_string().to_ascii_lowercase().contains("disconnect"),
            "{error:#}"
        );
    }
}

#[tokio::test]
async fn a_remote_bucket_client_reports_an_unavailable_listing_and_keeps_its_pool_ids() {
    let node = Node {
        grid_host: REMOTE.into(),
        ..Default::default()
    };
    let client = new_peer_s3_client(node, Arc::new(DefaultRpcClientHost));
    client.set_pools(vec![3, 8]);
    assert_eq!(client.get_pools(), [3, 8]);

    let ctx = Ctx::background();
    let error = client.list_buckets(&ctx, BucketOptions::default()).await.unwrap_err();
    assert_eq!(
        s3lite_errkit::find::<_, StorageError>(&error),
        Some(&StorageError::DiskNotFound)
    );
    let missing = client
        .get_bucket_info(&ctx, "catalog", BucketOptions::default())
        .await
        .unwrap();
    assert!(missing.name.is_empty());
    client
        .make_bucket(&ctx, "catalog", MakeBucketOptions::default())
        .await
        .unwrap();
    client
        .delete_bucket(&ctx, "catalog", DeleteBucketOptions::default())
        .await
        .unwrap();
}

#[tokio::test]
async fn storage_port_append_sends_the_drive_and_object_identifiers_with_the_buffer() {
    let grid = DisconnectedGrid::new();
    let endpoint = new_endpoint(&format!("{REMOTE}/data/drive-b")).unwrap();
    let (host, request) = in_memory_http_peer(200, Vec::new());
    let disk = new_storage_rest_client(endpoint, false, &grid.manager, host).unwrap();
    let storage: &dyn StorageAPI = &disk;
    storage.set_disk_id("drive-14");
    let body = vec![0, 0xff, 13];
    storage
        .append_file(&Ctx::background(), "catalog".into(), "part-8".into(), body.clone())
        .await
        .unwrap();
    let seen = request.await.unwrap();
    assert!(seen.first_line.starts_with(&format!(
        "POST {STORAGE_REST_PREFIX}/data/drive-b/{STORAGE_REST_VERSION}{STORAGE_REST_METHOD_APPEND_FILE}?"
    )));
    for parameter in ["did=drive-14", "fp=part-8", "vol=catalog"] {
        assert!(seen.first_line.contains(parameter), "{}", seen.first_line);
    }
    assert_eq!(seen.body, body);
}

#[tokio::test]
async fn storage_port_read_preserves_the_bytes_and_reports_a_truncated_body() {
    let grid = DisconnectedGrid::new();
    let endpoint = new_endpoint(&format!("{REMOTE}/data/drive-b")).unwrap();
    let (host, _) = in_memory_http_peer(200, b"xy".to_vec());
    let disk = new_storage_rest_client(endpoint, false, &grid.manager, host).unwrap();
    let storage: &dyn StorageAPI = &disk;
    let mut bytes = [0; 4];
    let slice = FileSlice {
        offset: 2,
        buf: &mut bytes,
    };
    let error = storage
        .read_file(&Ctx::background(), StoragePath::new("catalog", "part-8"), slice, None)
        .await
        .unwrap_err();
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::UnexpectedEof
    );
    assert_eq!(&bytes[..2], b"xy");
}

#[tokio::test]
async fn storage_constructor_refuses_a_drive_with_no_matching_grid_peer() {
    let grid = DisconnectedGrid::new();
    let endpoint = new_endpoint("http://absent.example.test:9000/data/drive-b").unwrap();
    let (host, request) = in_memory_http_peer(200, Vec::new());
    let error = new_storage_rest_client(endpoint, false, &grid.manager, host)
        .err()
        .unwrap();
    assert!(
        error
            .to_string()
            .contains("unable to find connection for http://absent.example.test:9000"),
        "{error:#}"
    );
    assert!(request.await.is_err());
}

#[tokio::test]
async fn storage_health_distinguishes_a_missing_drive_from_a_reachable_refusal() {
    let grid = DisconnectedGrid::new();
    let endpoint = new_endpoint(&format!("{REMOTE}/data/drive-b")).unwrap();
    for (status, bytes, expected) in [
        (200, Vec::new(), true),
        (503, b"temporarily read-only".to_vec(), true),
        (503, StorageError::DiskNotFound.to_string().into_bytes(), false),
    ] {
        let (host, request) = in_memory_http_peer(status, bytes);
        let storage = new_storage_rest_client(endpoint.clone(), true, &grid.manager, host).unwrap();
        let probe = storage.rest_client.health_check_fn.as_ref().unwrap();
        assert_eq!(probe().await, expected);
        let path = request.await.unwrap().first_line;
        assert!(
            path.contains(s3lite_rpc_proto::cmd::STORAGE_REST_METHOD_HEALTH),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_streaming_read_returns_the_payload_through_the_storage_port() {
    use tokio::io::AsyncReadExt;

    let grid = DisconnectedGrid::new();
    let endpoint = new_endpoint(&format!("{REMOTE}/data/drive-b")).unwrap();
    let (host, request) = in_memory_http_peer(200, b"part-data".to_vec());
    let storage = new_storage_rest_client(endpoint, false, &grid.manager, host).unwrap();
    let storage: &dyn StorageAPI = &storage;
    let mut stream = storage
        .read_file_stream(&Ctx::background(), StoragePath::new("catalog", "part-8"), 2, 9)
        .await
        .unwrap();
    let mut bytes = Vec::new();
    assert_eq!(stream.read_to_end(&mut bytes).await.unwrap(), 9);
    assert_eq!(bytes, b"part-data");
    let seen = request.await.unwrap();
    assert!(seen.first_line.starts_with("GET "), "{}", seen.first_line);
    assert!(
        seen.first_line
            .contains(s3lite_rpc_proto::cmd::STORAGE_REST_METHOD_READ_FILE_STREAM)
    );
}
