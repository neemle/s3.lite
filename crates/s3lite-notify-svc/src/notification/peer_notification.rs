use crate::prelude::{Error, Result, default_vec};
use crate::{
    AppState, EndpointServerPools, GLOBAL_CONTEXT, HostPorts, MetricV2, NotificationHandle,
    NotificationPeerErr, NotifyState, ReplState, SpeedTestResult, admin_types,
    drive_speed_test, get_offline_disks, new_peer_rest_clients, peers_log_once_if, rpc_host_of,
};
use std::sync::{Arc, Mutex};
use crate::internal::ioutil as xioutil;
use s3lite_urlkit as url;
use futures::future::BoxFuture;
use crate::internal::logger;
use crate::pkg::workers;
use s3lite_ctx::Ctx;
use tokio::sync::mpsc;
use s3lite_rpc_client::cmd::PeerRESTClient;
use crate::notification::NotificationSys;
use crate::notification::notification_group::NotificationGroup;

// WithNPeers returns a new NotificationGroup with length of errs slice upto nerrs,
// upon Wait() errors are returned collected from all tasks.
pub(crate) fn with_n_peers(nerrs: usize) -> NotificationGroup {
    // a node without peers still has one slot
    let nerrs = nerrs.max(1);
    let worker_pool = Arc::new(workers::new(nerrs).expect("a group has at least one worker"));
    NotificationGroup {
        errs: Arc::new(parking_lot::Mutex::new(default_vec(nerrs))),
        workers: worker_pool,
        retry_count: 3,
    }
}

/// The task of one call to one peer: its output is stored at the index of the peer.
pub(super) fn peer_call_task<Output, Call>(call: Arc<Call>, peer: Arc<PeerRESTClient>, ctx: Ctx, outputs: Arc<std::sync::Mutex<Vec<Output>>>, index: usize) -> BoxFuture<'static, Result<()>>
where
    Output: Send + 'static,
    Call: Fn(Arc<PeerRESTClient>, Ctx) -> BoxFuture<'static, Result<Output>> + Send + Sync + 'static,
{
    Box::pin(async move {
        let output = call(peer, ctx).await?;
        outputs.lock().unwrap()[index] = output;
        Ok(())
    })
}

/// The context that tags what is logged with the address of the peer it is about.
pub(crate) fn peer_log_ctx(ctx: &Ctx, tag: &str, address: &str) -> Ctx {
    let req_info = logger::ReqInfo::default();
    req_info.append_tags(tag, address);
    logger::set_req_info(ctx, req_info)
}

/// Logs the errors that the peers answered with, once per peer.
pub(crate) fn log_peer_errors(ctx: &Ctx, peer_errs: &[NotificationPeerErr]) {
    for peer_err in peer_errs.iter().filter(|peer_err| peer_err.err.is_some()) {
        let address = peer_err.host.string();
        peers_log_once_if(&peer_log_ctx(ctx, "peerAddress", &address), peer_err.err.as_ref(), &address, &[]);
    }
}

/// Forwards what a peer streams to `to`, until the peer ends its stream or the context is done.
pub(crate) async fn forward_channel<Item: Send + 'static>(ctx: Ctx, mut from: mpsc::Receiver<Item>, to: mpsc::Sender<Item>) {
    loop {
        let item = tokio::select! {
            item = from.recv() => item,
            _ = ctx.cancelled() => None,
        };
        let Some(item) = item else {
            return;
        };
        tokio::select! {
            _ = to.send(item) => {}
            _ = ctx.cancelled() => {
                return;
            }
        }
    }
}

/// Closes `sender` once every task of `tasks` is done: the stream it feeds then ends.
pub(crate) fn close_when_done<Item: Send + 'static>(mut tasks: tokio::task::JoinSet<()>, sender: mpsc::Sender<Item>) {
    tokio::spawn(async move {
        while tasks.join_next().await.is_some() {}
        xioutil::safe_close(Some(sender));
    });
}

/// What a peer that does not answer reports about itself: it is offline, and so are its drives.
pub(super) fn offline_server_properties(endpoints: &EndpointServerPools, endpoint: String) -> admin_types::ServerProperties {
    admin_types::ServerProperties {
        disks: get_offline_disks(&endpoint, endpoints),
        endpoint,
        state: admin_types::ITEM_OFFLINE.to_string(),
        ..Default::default()
    }
}

// NewNotificationSys - creates new notification system object.
pub fn new_notification_sys(endpoints: EndpointServerPools, app: &'static AppState) -> NotificationSys {
    let (remote, all) = new_peer_rest_clients(&endpoints, rpc_host_of(app));
    NotificationSys::new(remote, all, app)
}

// The notification system as the process state holds it (what the composition root and the test beds install).
pub fn new_notification_handle(endpoints: EndpointServerPools, app: &'static AppState) -> Arc<dyn NotificationHandle> {
    Arc::new(new_notification_sys(endpoints, app))
}

// The concrete notification system of a state (test beds; production code goes through the traits).
pub fn notification_system(notify: &NotifyState) -> Arc<NotificationSys> {
    let handle = notify.notification_sys.as_ref().expect("the notification system is installed");
    handle.hub_into_any_arc().downcast::<NotificationSys>().unwrap_or_else(|_| panic!("the installed notification system is the NotificationSys of this crate"))
}

/// The URL of a node: the scheme the cluster speaks and the host.
pub(super) fn node_url(scheme: &str, host: String) -> String {
    url::URL { scheme: scheme.to_string(), host, ..Default::default() }.string()
}

/// The result of a speed test that could not run: it carries why.
pub(super) fn speed_test_failure(error: Error) -> SpeedTestResult {
    SpeedTestResult { error: error.to_string(), ..Default::default() }
}

/// Opens the stream that `call` opens on one peer, and keeps its channel at the index of the peer.
pub(super) async fn open_peer_stream<Call>(client: Arc<PeerRESTClient>, call: Arc<Call>, ctx: Ctx, peer_channels: Arc<Mutex<Vec<Option<mpsc::Receiver<MetricV2>>>>>, index: usize) -> Result<()>
where
    Call: Fn(Arc<PeerRESTClient>, Ctx) -> futures::future::BoxFuture<'static, Result<mpsc::Receiver<MetricV2>>>,
{
    let channel = call(client, ctx).await?;
    peer_channels.lock().unwrap()[index] = Some(channel);
    Ok(())
}

/// Runs the drive speed test on a peer and sends its result; a peer that fails reports the error as the result.
pub(super) async fn peer_drive_speed_test(client: Arc<PeerRESTClient>, ctx: Ctx, options: admin_types::DriveSpeedTestOpts, sender: mpsc::Sender<admin_types::DriveSpeedTestResult>) {
    let (response, error) = match client.drive_speed_test(&ctx, options).await {
        Ok(response) => (response, None),
        Err(error) => (admin_types::DriveSpeedTestResult { error: error.to_string(), ..Default::default() }, Some(error)),
    };
    tokio::select! {
        _ = ctx.cancelled() => {}
        _ = sender.send(response) => {}
    }
    peers_log_once_if(&peer_log_ctx(&GLOBAL_CONTEXT, "remotePeer", &client.host.string()), error.as_ref(), &client.host.string(), &[]);
}

/// Runs the drive speed test on this node and sends its result.
pub(super) async fn local_drive_speed_test(app: &'static AppState, ctx: Ctx, options: admin_types::DriveSpeedTestOpts, sender: mpsc::Sender<admin_types::DriveSpeedTestResult>) {
    tokio::select! {
        _ = ctx.cancelled() => {}
        // TODO(port): driveSpeedTest takes a CancellationToken in its port
        result = async { drive_speed_test(app, &s3lite_ctx::Ctx::from(ctx.to_token()), options).await } => { let _ = sender.send(result).await; }
    }
}

/// Sends the replication MRF of this node, when the node filter asks for it.
pub(super) async fn local_replication_mrf(repl: &'static ReplState, rt: HostPorts<'static>, ctx: Ctx, bucket: String, node: String, sender: mpsc::Sender<admin_types::ReplicationMRF>) {
    if node != "all" && node != rt.node.local_node_name().as_str() {
        return;
    }
    let Ok(mut mrf) = repl.replication_pool.get_value().await.unwrap().get_mrf(&ctx, &bucket).await else {
        return;
    };
    while let Some(entry) = mrf.recv().await {
        tokio::select! {
            _ = ctx.cancelled() => {
                return;
            }
            _ = sender.send(entry) => {}
        }
    }
}
