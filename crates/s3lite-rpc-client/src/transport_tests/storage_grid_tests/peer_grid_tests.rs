use std::future::Future;
use std::sync::Arc;

use futures::FutureExt;
use s3lite_dsync::{
    LockArgs, LockResp, NetLocker, RESP_ERR, RESP_LOCK_CONFLICT, RESP_LOCK_NOT_FOUND, RESP_LOCK_NOT_INITIALIZED,
    RESP_OK,
};
use s3lite_grid::internal::grid::{self, HandlerID, RoundTripper};
use s3lite_kernel::domain::kernel::net::must_parse_host;
use s3lite_rpc_proto::cmd::{LockError, PEER_REST_METRICS};
use s3lite_types::cmd::{StorageError, new_endpoint};
use serde_json::{Value, json};
use tokio::io::DuplexStream;

use super::{GridPeer, grid_request};
use crate::RpcClientHost;
use crate::cmd::{PeerRESTClient, new_peer_rest_client, newlock_rest_client};

pub(super) struct ConnectedHost(pub(super) Arc<grid::Manager>);

impl RpcClientHost for ConnectedHost {
    fn grid(&self) -> Option<Arc<grid::Manager>> {
        Some(self.0.clone())
    }

    fn lock_grid(&self) -> Option<Arc<grid::Manager>> {
        Some(self.0.clone())
    }
}

pub(super) fn peer_client(peer: &GridPeer) -> PeerRESTClient {
    let address = peer.remote.trim_start_matches("http://");
    new_peer_rest_client(
        &must_parse_host(address),
        peer.remote,
        Arc::new(ConnectedHost(peer.manager.clone())),
    )
}

pub(super) async fn diagnostic<T>(
    wire: &mut DuplexStream,
    call: impl Future<Output = anyhow::Result<T>>,
    handler: HandlerID,
    data: Value,
) -> (T, grid::MSS) {
    let mut response = grid::JSON::<Value>::default();
    response.set(Some(Box::new(data)));
    let (result, request) =
        grid_request(wire, call, handler, None, Ok(response.marshal_msg(Vec::new()).unwrap())).await;
    let mut fields = grid::new_mss();
    assert!(fields.unmarshal_msg(&request).unwrap().is_empty());
    (result.unwrap(), fields)
}

#[tokio::test]
async fn peer_diagnostics_keep_the_reported_hardware_and_process_details() {
    let mut peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());

    let (server, args) = diagnostic(
        &mut peer.wire,
        client.server_info(&ctx, true),
        grid::HANDLER_SERVER_INFO,
        json!({ "endpoint": peer.remote, "state": "online", "uptime": 665 }),
    )
    .await;
    assert_eq!(args.get_value(PEER_REST_METRICS), "true");
    assert_eq!(server.endpoint, peer.remote);
    assert_eq!(server.uptime, 665);
    assert!(client.is_online());
    assert_eq!(client.string(), peer.remote.trim_start_matches("http://"));
    client.close().unwrap();
    assert!(client.is_online(), "grid is still connected");

    let (cpu, _) = diagnostic(
        &mut peer.wire,
        client.get_cp_us(&ctx),
        grid::HANDLER_GET_CP_US,
        json!({ "cpus": [{ "model_name": "Xeon", "cores": 16 }] }),
    )
    .await;
    assert_eq!(cpu.cp_us.len(), 1);
    assert_eq!((cpu.cp_us[0].model_name.as_str(), cpu.cp_us[0].cores), ("Xeon", 16));

    let (net, _) = diagnostic(
        &mut peer.wire,
        client.get_net_info(&ctx),
        grid::HANDLER_GET_NET_INFO,
        json!({ "interface": "eth0", "driver": "virtio_net" }),
    )
    .await;
    assert_eq!((net.interface.as_str(), net.driver.as_str()), ("eth0", "virtio_net"));

    let (disks, _) = diagnostic(
        &mut peer.wire,
        client.get_partitions(&ctx),
        grid::HANDLER_GET_PARTITIONS,
        json!({ "partitions": [{ "device": "/dev/sdb", "mountpoint": "/data", "space_free": 8192 }] }),
    )
    .await;
    assert_eq!(disks.partitions.len(), 1);
    assert_eq!(disks.partitions[0].device, "/dev/sdb");
    assert_eq!(disks.partitions[0].space_free, 8192);

    let (os, _) = diagnostic(
        &mut peer.wire,
        client.get_os_info(&ctx),
        grid::HANDLER_GET_OS_INFO,
        json!({ "info": { "hostname": "node-b", "uptime": 1000 } }),
    )
    .await;
    assert_eq!((os.info.hostname.as_str(), os.info.uptime), ("node-b", 1000));

    let (mem, _) = diagnostic(
        &mut peer.wire,
        client.get_mem_info(&ctx),
        grid::HANDLER_GET_MEM_INFO,
        json!({ "total": 8388608, "limit": 4194304 }),
    )
    .await;
    assert_eq!((mem.total, mem.limit), (8388608, 4194304));

    let (process, _) = diagnostic(
        &mut peer.wire,
        client.get_proc_info(&ctx),
        grid::HANDLER_GET_PROC_INFO,
        json!({ "pid": 483, "cmd_line": "s3lite server /data" }),
    )
    .await;
    assert_eq!(process.pid, 483);
    assert_eq!(process.cmd_line, "s3lite server /data");
}

#[tokio::test]
async fn peer_system_diagnostics_preserve_the_services_and_errors_reported_by_the_node() {
    let mut peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());

    let (services, _) = diagnostic(
        &mut peer.wire,
        client.get_se_linux_info(&ctx),
        grid::HANDLER_GET_SYS_SERVICES,
        json!({ "services": [{ "name": "selinux", "status": "enforcing" }] }),
    )
    .await;
    assert_eq!(services.services.len(), 1);
    assert_eq!(services.services[0].name, "selinux");
    assert_eq!(services.services[0].status, "enforcing");

    let (errors, _) = diagnostic(
        &mut peer.wire,
        client.get_sys_errors(&ctx),
        grid::HANDLER_GET_SYS_ERRORS,
        json!({ "errors": ["sdb: write failure", "sdc: I/O timeout"] }),
    )
    .await;
    assert_eq!(errors.errors, ["sdb: write failure", "sdc: I/O timeout"]);

    let (heal, _) = diagnostic(
        &mut peer.wire,
        client.background_heal_status(&ctx),
        grid::HANDLER_BACKGROUND_HEAL_STATUS,
        json!({ "ScannedItemsCount": 37, "HealDisks": ["/data"] }),
    )
    .await;
    assert_eq!(heal.scanned_items_count, 37);
    assert_eq!(heal.heal_disks, ["/data"]);
}

#[tokio::test]
async fn peer_config_measures_roundtrip_while_preserving_clock_details() {
    let mut peer = GridPeer::connect().await;
    let client = peer_client(&peer);
    let ctx = grid::Ctx::from(peer.ctx.to_token());

    let (config, _) = diagnostic(
        &mut peer.wire, client.get_sys_config(&ctx), grid::HANDLER_GET_SYS_CONFIG,
        json!({ "config": { "time-info": { "time_zone": "UTC", "current_time": "2026-11-27T01:02:03Z" }, "kernel": "Linux" } }),
    ).await;
    assert_eq!(config.config["time-info"]["time_zone"], "UTC");
    assert_eq!(config.config["time-info"]["current_time"], "2026-11-27T01:02:03Z");
    let roundtrip = config.config["time-info"]["roundtrip_duration"].as_i64().unwrap();
    assert!((0..5000).contains(&roundtrip));
    assert_eq!(config.config["kernel"], "Linux");

    let (old, _) = diagnostic(
        &mut peer.wire,
        client.get_sys_config(&ctx),
        grid::HANDLER_GET_SYS_CONFIG,
        json!({ "config": { "kernel": "Linux" } }),
    )
    .await;
    assert_eq!(old.config["kernel"], "Linux");
    assert!(!old.config.contains_key("time-info"));

    let (partial, _) = diagnostic(
        &mut peer.wire,
        client.get_sys_config(&ctx),
        grid::HANDLER_GET_SYS_CONFIG,
        json!({ "config": { "time-info": null, "kernel": "Linux" } }),
    )
    .await;
    assert!(partial.config["time-info"].is_null());
    assert_eq!(partial.config["kernel"], "Linux");

    let (failed, _) = grid_request(
        &mut peer.wire,
        client.get_sys_config(&ctx),
        grid::HANDLER_GET_SYS_CONFIG,
        None,
        Err(StorageError::DiskNotFound),
    )
    .await;
    assert_eq!(failed.unwrap_err().to_string(), StorageError::DiskNotFound.to_string());
}

#[tokio::test]
async fn lock_results_distinguish_contention_missing_and_unavailable_locks() {
    let mut peer = GridPeer::connect().await;
    let endpoint = new_endpoint(&format!("{}/data", peer.remote)).unwrap();
    let connected = ConnectedHost(peer.manager.clone());
    let remote = newlock_rest_client(endpoint, &connected);
    let lock: &dyn NetLocker = &remote;
    assert!(lock.is_online());
    assert_eq!(lock.string(), peer.remote);
    assert!(!remote.is_local());

    let args = LockArgs {
        uid: "write-lock-7".into(),
        resources: vec!["catalog/reports/q4.csv".into()],
        owner: "node-a".into(),
        quorum: Some(2),
        ..Default::default()
    };
    for code in [
        RESP_OK,
        RESP_LOCK_CONFLICT,
        RESP_LOCK_NOT_FOUND,
        RESP_LOCK_NOT_INITIALIZED,
        RESP_ERR,
    ] {
        let err = if code == RESP_ERR { "context canceled" } else { "" };
        let response = LockResp { code, err: err.into() };
        let (call, handler) = if code == RESP_LOCK_NOT_FOUND {
            (
                lock.refresh(peer.ctx.to_token(), args.clone()).boxed(),
                grid::HANDLER_LOCK_REFRESH,
            )
        } else {
            (
                lock.lock_exclusive(peer.ctx.to_token(), args.clone()).boxed(),
                grid::HANDLER_LOCK_LOCK,
            )
        };
        let (result, request) = grid_request(
            &mut peer.wire,
            call,
            handler,
            None,
            Ok(response.marshal_msg(Vec::new()).unwrap()),
        )
        .await;
        let mut received = LockArgs::default();
        assert!(received.unmarshal_msg(&request).unwrap().is_empty());
        assert_eq!(received.uid, args.uid);
        assert_eq!(received.resources, args.resources);
        assert_eq!(received.quorum, args.quorum);
        match code {
            RESP_OK => assert!(result.unwrap()),
            RESP_LOCK_CONFLICT | RESP_LOCK_NOT_FOUND => assert!(!result.unwrap()),
            RESP_LOCK_NOT_INITIALIZED => assert_eq!(
                result.unwrap_err().downcast_ref::<LockError>(),
                Some(&LockError::NotInitialized)
            ),
            _ => assert_eq!(result.unwrap_err().to_string(), response.err),
        }
    }
}
