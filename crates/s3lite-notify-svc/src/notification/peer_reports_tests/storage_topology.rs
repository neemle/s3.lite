use super::{RpcReply, acknowledgement, cluster_inventory::report_system, control_plane::connected_system, grid};
use crate::{AppState, NotificationHandle, NotificationSys, admin_types};
use s3lite_ctx::Ctx;
use s3lite_types::cmd::{Endpoint, EndpointServerPools, Endpoints, PoolEndpoints, StorageInfo};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

mod local_storage;
mod pools;

use local_storage::LocalStorage;
use pools::LocalPools;

fn available_disk(endpoint: &str) -> admin_types::Disk {
    admin_types::Disk {
        endpoint: endpoint.into(),
        state: admin_types::DRIVE_STATE_OK.into(),
        available_space: 3072,
        total_space: 4096,
        ..Default::default()
    }
}

fn install_storage(app: &AppState) -> Arc<LocalStorage> {
    let storage = Arc::new(LocalStorage::with_info(StorageInfo {
        backend: admin_types::BackendInfo {
            standard_sc_parity: 2,
            ..Default::default()
        },
        disks: vec![available_disk("/data/local")],
        ..Default::default()
    }));
    app.infra.objects.svc_set(Some(storage.clone()));
    storage
}

fn storage_reply() -> RpcReply {
    let mut info = grid::JSON::default();
    info.set(Some(Box::new(StorageInfo {
        disks: vec![available_disk("/data/remote")],
        ..Default::default()
    })));
    RpcReply {
        handler: grid::HANDLER_STORAGE_INFO,
        fields: &[("metrics", "true")],
        payload: info.marshal_msg(Vec::new()).unwrap(),
    }
}

#[tokio::test]
async fn storage_reporting_combines_the_live_and_offline_peer_disks_with_local_disks() {
    let (sys, ctx, task) = report_system(vec![storage_reply()]).await;
    let app = sys.deps.process;
    let offline = Endpoint {
        url: s3lite_urlkit::URL {
            scheme: "http".into(),
            host: "node-offline.invalid:9000".into(),
            path: "/disk1".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let offline_endpoint = offline.string();
    *app.cells.rt.endpoints.write() = EndpointServerPools(vec![PoolEndpoints {
        endpoints: Endpoints(vec![offline]),
        ..Default::default()
    }]);
    let storage = install_storage(app);
    let hub: &dyn NotificationHandle = &sys;
    let report = hub.storage_info(&ctx, &*storage, true).await;
    assert_eq!(report.backend.standard_sc_parity, 2);
    assert_eq!(report.disks.len(), 3);
    assert_eq!(report.disks[0], available_disk("/data/remote"));
    assert_eq!(report.disks[1].endpoint, offline_endpoint);
    assert_eq!(report.disks[1].state, admin_types::ITEM_OFFLINE.to_string());
    assert_eq!(report.disks[2], available_disk("/data/local"));
    ctx.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn stopping_rebalance_before_storage_initializes_skips_peer_rpc() {
    let app = Box::leak(Box::new(AppState::new()));
    let mut remote = super::peer(app, "http://node-a.invalid:9000", true);
    let queries = Arc::new(AtomicUsize::new(0));
    let counter = queries.clone();
    Arc::get_mut(&mut remote).unwrap().grid_conn = Box::new(move || {
        counter.fetch_add(1, Ordering::SeqCst);
        None
    });
    let sys = NotificationSys::new(vec![remote.clone()], vec![None, Some(remote)], app);
    let hub: &dyn NotificationHandle = &sys;
    hub.stop_rebalance(&Ctx::background()).await;
    assert_eq!(queries.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn stopping_rebalance_signals_the_peer_and_also_stops_the_installed_pool() {
    let (sys, ctx, task) = connected_system(vec![
        acknowledgement(grid::HANDLER_STOP_REBALANCE, &[]),
        acknowledgement(grid::HANDLER_STOP_REBALANCE, &[]),
    ])
    .await;
    let app = sys.deps.process;
    install_storage(app);
    let hub: &dyn NotificationHandle = &sys;
    hub.stop_rebalance(&ctx).await;

    let pools = Arc::new(LocalPools::default());
    app.infra.pools.svc_set(Some(pools.clone()));
    hub.stop_rebalance(&ctx).await;
    assert_eq!(pools.stops.load(Ordering::SeqCst), 1);
    ctx.cancel();
    task.await.unwrap();
}
