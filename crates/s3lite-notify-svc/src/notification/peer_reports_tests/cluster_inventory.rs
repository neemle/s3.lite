use super::{RpcReply, connected_peer, grid, grid_endpoints, peer};
use crate::{AppState, CollectMetricsOpts, NotificationHandle, NotificationSys, RealtimeMetrics, admin_types};
use admin_types::NodeInfo;
use s3lite_ctx::Ctx;
use tokio::task::JoinHandle;

const OFFLINE: &str = "node-offline.invalid:9000";

fn report_address() -> &'static str {
    grid_endpoints().1.strip_prefix("http://").unwrap()
}

fn inventory<T: NodeInfo + Default>() -> T {
    let mut info = T::default();
    info.set_addr(report_address());
    info
}

macro_rules! json_reply {
    ($handler:expr, $value:expr) => {{
        let mut report = grid::JSON::default();
        report.set(Some(Box::new($value)));
        RpcReply {
            handler: $handler,
            fields: &[],
            payload: report.marshal_msg(Vec::new()).unwrap(),
        }
    }};
}

pub(super) async fn report_system(replies: Vec<RpcReply>) -> (NotificationSys, Ctx, JoinHandle<()>) {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background().child();
    let (connected, task) = connected_peer(app, &ctx, replies).await;
    let offline = peer(app, "http://node-offline.invalid:9000", false);
    let sys = NotificationSys::new(
        vec![connected.clone(), offline.clone()],
        vec![None, Some(connected), Some(offline)],
        app,
    );
    (sys, ctx, task)
}

fn assert_node_addresses<T: NodeInfo>(replies: Vec<T>) {
    let addresses = replies.iter().map(NodeInfo::get_addr).collect::<Vec<_>>();
    assert_eq!(addresses, [report_address(), OFFLINE]);
}

#[tokio::test]
async fn hardware_reports_preserve_node_order_even_when_a_peer_is_offline() {
    let (sys, ctx, task) = report_system(vec![
        json_reply!(grid::HANDLER_GET_CP_US, inventory::<admin_types::CPUs>()),
        json_reply!(grid::HANDLER_GET_NET_INFO, inventory::<admin_types::NetInfo>()),
        json_reply!(grid::HANDLER_GET_PARTITIONS, inventory::<admin_types::Partitions>()),
        json_reply!(grid::HANDLER_GET_OS_INFO, inventory::<admin_types::OSInfo>()),
        json_reply!(grid::HANDLER_GET_MEM_INFO, inventory::<admin_types::MemInfo>()),
    ])
    .await;
    let handle: &dyn NotificationHandle = &sys;
    assert_node_addresses(handle.get_cp_us(&ctx).await);
    assert_node_addresses(handle.get_net_info(&ctx).await);
    assert_node_addresses(handle.get_partitions(&ctx).await);
    assert_node_addresses(handle.get_os_info(&ctx).await);
    assert_node_addresses(handle.get_mem_info(&ctx).await);
    ctx.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn system_reports_identify_the_reporting_and_unreachable_peers() {
    let (sys, ctx, task) = report_system(vec![
        json_reply!(grid::HANDLER_GET_PROC_INFO, inventory::<admin_types::ProcInfo>()),
        json_reply!(grid::HANDLER_GET_SYS_CONFIG, inventory::<admin_types::SysConfig>()),
        json_reply!(grid::HANDLER_GET_SYS_SERVICES, inventory::<admin_types::SysServices>()),
        json_reply!(grid::HANDLER_GET_SYS_ERRORS, inventory::<admin_types::SysErrors>()),
    ])
    .await;
    let handle: &dyn NotificationHandle = &sys;
    assert_node_addresses(handle.get_proc_info(&ctx).await);
    assert_node_addresses(handle.get_sys_config(&ctx).await);
    assert_node_addresses(handle.get_sys_services(&ctx).await);
    assert_node_addresses(handle.get_sys_errors(&ctx).await);
    ctx.cancel();
    task.await.unwrap();
}

fn realtime_reply() -> RpcReply {
    let mut report = RealtimeMetrics::default();
    report.realtime_metrics.hosts.push(report_address().into());
    json_reply!(grid::HANDLER_GET_METRICS, report)
}

#[tokio::test]
async fn realtime_reports_distinguish_a_filtered_peer_from_a_failed_query() {
    let (sys, ctx, task) = report_system(vec![realtime_reply(), realtime_reply()]).await;
    let handle: &dyn NotificationHandle = &sys;
    let options = CollectMetricsOpts {
        hosts: [report_address().to_owned()].into(),
        ..Default::default()
    };
    let selected = handle.get_metrics(&ctx, admin_types::METRICS_CPU, options).await;
    assert_eq!(selected[0].realtime_metrics.hosts, [report_address()]);
    assert!(selected[1].realtime_metrics.errors.is_empty());

    let all = handle
        .get_metrics(&ctx, admin_types::METRICS_CPU, CollectMetricsOpts::default())
        .await;
    assert_eq!(all[0].realtime_metrics.hosts, [report_address()]);
    let errors = &all[1].realtime_metrics.errors;
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains(OFFLINE));
    assert!(errors[0].ends_with("(rpc)"));
    ctx.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn lock_reports_keep_empty_peer_locks_apart_from_an_unreachable_peers_slot() {
    let (sys, ctx, task) = report_system(vec![RpcReply {
        handler: grid::HANDLER_GET_LOCKS,
        fields: &[],
        payload: vec![0x80], // Empty MessagePack map, from a peer with no active locks.
    }])
    .await;
    let app = sys.deps.process;
    let locker = std::sync::Arc::new(crate::new_local_locker(app));
    let resource = "photos/one.jpg";
    let request = crate::internal::dsync::LockArgs {
        resources: vec![resource.to_owned()],
        uid: "upload-1".into(),
        ..Default::default()
    };
    assert!(locker.lock_exclusive(ctx.to_token(), request).await.unwrap());
    app.infra.lock_server.svc_set(Some(locker));

    let hub: &dyn NotificationHandle = &sys;
    let reports = hub.get_locks(&ctx, "local.example.invalid:9000").await;
    assert_eq!(reports.len(), 3);
    let remote = reports[0].as_ref().unwrap();
    assert_eq!(remote.addr, report_address());
    assert!(remote.locks.is_empty());
    assert!(reports[1].is_none());
    let local = reports[2].as_ref().unwrap();
    assert_eq!(local.addr, "local.example.invalid:9000");
    assert_eq!(local.locks[resource][0].uid, "upload-1");
    ctx.cancel();
    task.await.unwrap();
}
