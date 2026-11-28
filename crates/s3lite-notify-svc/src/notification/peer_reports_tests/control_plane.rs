use super::{RpcReply, acknowledgement, connected_peer, grid};
use crate::{AppState, NotificationHandle, NotificationPeerErr, NotificationSys, ServiceRestart, admin_types};
use s3lite_ctx::Ctx;
use tokio::task::JoinHandle;

pub(super) async fn connected_system(replies: Vec<RpcReply>) -> (NotificationSys, Ctx, JoinHandle<()>) {
    let app = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background().child();
    let (peer, task) = connected_peer(app, &ctx, replies).await;
    let sys = NotificationSys::new(vec![peer.clone()], vec![None, Some(peer)], app);
    (sys, ctx, task)
}

#[tokio::test]
async fn metadata_and_topology_updates_forward_the_bucket_upload_and_rebalance_state() {
    let (system, ctx, task) = connected_system(vec![
        acknowledgement(grid::HANDLER_LOAD_BUCKET_METADATA, &[("bucket", "photos")]),
        acknowledgement(grid::HANDLER_CLEAR_UPLOAD_ID, &[("up-id", "upload-123")]),
        acknowledgement(grid::HANDLER_LOAD_TRANSITION_TIER_CONFIG, &[]),
        acknowledgement(grid::HANDLER_RELOAD_POOL_META, &[]),
        acknowledgement(grid::HANDLER_LOAD_REBALANCE_META, &[("start-rebalance", "true")]),
    ])
    .await;
    let hub: &dyn NotificationHandle = &system;
    hub.load_bucket_metadata(&ctx, "photos").await;
    hub.delete_upload_id(&ctx, "upload-123").await;
    hub.load_transition_tier_config(&ctx).await;
    hub.reload_pool_meta(&ctx).await;
    hub.load_rebalance_meta(&ctx, true).await;
    ctx.cancel();
    task.await.unwrap();
}

fn assert_ack(reply: Vec<NotificationPeerErr>, address: &str) {
    assert_eq!(reply.len(), 1);
    assert_eq!(reply[0].host.string(), address);
    assert!(reply[0].err.is_none(), "{:?}", reply[0].err);
}

#[tokio::test]
async fn service_control_keeps_peer_acknowledgements_and_updates_the_local_freeze_gate() {
    let (sys, ctx, task) = connected_system(vec![
        acknowledgement(grid::HANDLER_SIGNAL_SERVICE, &[("signal", "2"), ("sub-sys", "api")]),
        acknowledgement(grid::HANDLER_SIGNAL_SERVICE, &[("signal", "0"), ("dry-run", "true")]),
        acknowledgement(grid::HANDLER_SIGNAL_SERVICE, &[("signal", "3")]),
        acknowledgement(grid::HANDLER_SIGNAL_SERVICE, &[("signal", "4")]),
        acknowledgement(grid::HANDLER_RELOAD_SITE_REPLICATION_CONFIG, &[]),
    ])
    .await;
    let hub: &dyn NotificationHandle = &sys;
    let address = sys.peer_clients[0].host.string();
    assert_ack(hub.signal_config_reload("api").await, &address);
    assert_ack(hub.signal_service_v2(ServiceRestart, true, None).await, &address);
    assert_ack(hub.service_freeze(&ctx, true).await, &address);
    assert!(sys.deps.process.life.service_freeze.svc_arc().is_ok());
    assert_ack(hub.service_freeze(&ctx, false).await, &address);
    assert!(sys.deps.process.life.service_freeze.svc_arc().is_err());
    let reloaded = hub.reload_site_replication_config(&ctx).await;
    assert_eq!(reloaded.len(), 2);
    assert!(reloaded.iter().all(Option::is_none));
    ctx.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn healing_reports_preserve_each_peers_progress() {
    let mut payload = grid::JSON::default();
    payload.set(Some(Box::new(admin_types::BgHealState {
        scanned_items_count: 100,
        heal_disks: vec!["/data/replacement".into()],
        ..Default::default()
    })));
    let (sys, ctx, task) = connected_system(vec![RpcReply {
        handler: grid::HANDLER_BACKGROUND_HEAL_STATUS,
        fields: &[],
        payload: payload.marshal_msg(Vec::new()).unwrap(),
    }])
    .await;
    let hub: &dyn NotificationHandle = &sys;
    let (reports, errors) = hub.background_heal_status(&ctx).await;
    assert_ack(errors, &sys.peer_clients[0].host.string());
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].scanned_items_count, 100);
    assert_eq!(reports[0].heal_disks, ["/data/replacement"]);
    ctx.cancel();
    task.await.unwrap();
}

#[test]
fn peer_hash_slots_return_the_same_peer_and_keep_the_local_slot_empty() {
    let app = Box::leak(Box::new(AppState::new()));
    let remote = super::peer(app, "http://node-a.invalid:9000", true);
    let sys = NotificationSys::new(vec![remote.clone()], vec![None, Some(remote.clone())], app);
    let hub: &dyn NotificationHandle = &sys;
    let texts = (0..16).map(|i| format!("photos/{i}.jpg")).collect::<Vec<_>>();
    let slot = |text: &String| xxhash_rust::xxh64::xxh64(text.as_bytes(), 0) % 2;
    let local = texts.iter().find(|text| slot(text) == 0).unwrap();
    let peer = texts.iter().find(|text| slot(text) == 1).unwrap();
    assert!(hub.rest_client_from_hash(local).is_none());
    for _ in 0..2 {
        let selected = hub.rest_client_from_hash(peer).unwrap();
        assert!(std::sync::Arc::ptr_eq(&selected, &remote));
    }
}
