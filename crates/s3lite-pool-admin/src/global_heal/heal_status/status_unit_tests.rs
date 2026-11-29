use super::{get_local_background_heal_status, set_status};
use crate::global_heal::ResultSink;
use crate::{AppState, BG_HEALING_UUID};
use parking_lot::{Mutex, RwLock};
use s3lite_admin_types::{BgHealState, Disk, HEAL_ITEM_BUCKET, HEAL_ITEM_OBJECT, HealOpts};
use s3lite_ctx::Ctx;
use s3lite_heal::{
    AllHealState, HealDoneCh, HealEntryResult, HealSequence, HealSequenceState, HealSequenceStatus, new_heal_state,
};
use s3lite_ports::cmd::HealingTracker;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::mpsc;

fn disk(endpoint: &str, disk_index: i64, healing: bool) -> Disk {
    Disk {
        endpoint: endpoint.to_string(),
        pool_index: 4,
        set_index: 2,
        disk_index,
        healing,
        ..Default::default()
    }
}

fn install_background_state(app: &AppState, ctx: &Ctx) -> Arc<AllHealState> {
    let state = new_heal_state(ctx.clone(), false);
    app.heal.background_heal_state.svc_set(Some(state.clone()));
    state
}

fn sequence(ctx: &Ctx, token: &str) -> Arc<HealSequence> {
    let app = Box::leak(Box::new(AppState::new()));
    let (sender, receiver) = mpsc::channel(1);
    let started = Timestamp::from_secs_nanos(1_700_000_000, 0);
    Arc::new(HealSequence {
        bucket: "photos".to_string(),
        object: String::new(),
        report_progress: false,
        start_time: started,
        client_token: token.to_string(),
        client_address: String::new(),
        force_started: false,
        traverse_and_heal_done_ch: HealDoneCh {
            tx: Mutex::new(Some(sender)),
            rx: tokio::sync::Mutex::new(receiver),
        },
        cancel_ctx: ctx.clone(),
        ctx: ctx.clone(),
        mutex: RwLock::new(HealSequenceState {
            end_time: None,
            settings: HealOpts::default(),
            current_status: HealSequenceStatus::default(),
            last_sent_result_index: 0,
            scanned_items_map: HashMap::from([(HEAL_ITEM_BUCKET, 2), (HEAL_ITEM_OBJECT, 7)]),
            healed_items_map: HashMap::new(),
            heal_failed_items_map: HashMap::new(),
            last_heal_activity: None,
        }),
        heal: &app.heal,
        app,
    })
}

#[test]
fn set_status_keeps_drive_order_by_index_and_marks_healing_as_high_priority() {
    let first = disk("drive-a", 0, false);
    let middle = disk("drive-m", 1, false);
    let last = disk("drive-z", 2, true);
    let input = [last.clone(), first.clone(), middle.clone()];

    let status = set_status("4-2", &input);
    assert_eq!(status.id, "4-2");
    assert_eq!((status.pool_index, status.set_index), (4, 2));
    assert_eq!(status.disks, [first, middle, last]);
    assert_eq!(status.heal_status, "Healing");
    assert_eq!(status.heal_priority, "high");
    assert_eq!(input[0].endpoint, "drive-z");
}

#[test]
fn set_status_leaves_heal_fields_empty_when_all_drives_are_idle() {
    let first = disk("drive-a", 0, false);
    let second = disk("drive-b", 1, false);
    let status = set_status("4-2", &[second.clone(), first.clone()]);

    assert_eq!((status.id.as_str(), status.pool_index, status.set_index), ("4-2", 4, 2));
    assert_eq!(status.disks, [first, second]);
    assert!(status.heal_status.is_empty());
    assert!(status.heal_priority.is_empty());
}

#[tokio::test]
async fn manual_sequence_alone_leaves_local_background_status_unavailable() {
    let ctx = Ctx::background();
    let app = AppState::new();
    let state = install_background_state(&app, &ctx);
    assert!(state.register(&sequence(&ctx, "manual-heal")).is_none());

    let (status, available) = get_local_background_heal_status(&app.heal, &ctx, None).await;
    assert!(!available);
    assert_eq!(status, BgHealState::default());
}

#[tokio::test]
async fn local_background_status_uses_scan_counts_and_tracked_endpoints_without_storage() {
    let ctx = Ctx::background();
    let app = AppState::new();
    let state = install_background_state(&app, &ctx);
    assert!(state.register(&sequence(&ctx, BG_HEALING_UUID)).is_none());
    for (id, endpoint) in [("slot-2", "drive-z"), ("slot-1", "drive-a")] {
        state.update_heal_status(&HealingTracker {
            id: id.to_string(),
            endpoint: endpoint.to_string(),
            ..Default::default()
        });
    }

    let (mut status, available) = get_local_background_heal_status(&app.heal, &ctx, None).await;
    assert!(available);
    status.heal_disks.sort();
    assert_eq!(
        status,
        BgHealState {
            scanned_items_count: 9,
            heal_disks: vec!["drive-a".to_string(), "drive-z".to_string()],
            ..Default::default()
        }
    );
}

#[tokio::test]
async fn canceling_a_blocked_result_leaves_the_channel_and_scan_count_unchanged() {
    let ctx = Ctx::background();
    let sequence = sequence(&ctx, BG_HEALING_UUID);
    let (results, mut receiver) = mpsc::channel(1);
    results.try_send(HealEntryResult::done("buffered".to_string())).unwrap();
    let sink = ResultSink {
        ctx: ctx.clone(),
        results,
        sequence: sequence.clone(),
    };

    ctx.cancel();
    assert!(!sink.send(HealEntryResult::success(8)).await);
    assert_eq!(sequence.get_scanned_items_count(), 9);
    assert_eq!(receiver.try_recv().unwrap().name, "buffered");
    assert!(matches!(receiver.try_recv(), Err(mpsc::error::TryRecvError::Empty)));
}
