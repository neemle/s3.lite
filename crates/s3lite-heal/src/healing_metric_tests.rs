//! The names of the kinds of healing metrics, the wait for a quiet node, the heal tasks that find no background sequence and the
//! heal services that are installed on their first use.
use s3lite_admin_types as admin_types;
use s3lite_ctx::Ctx;
use crate::{
    AppState, BackgroundHealProgress, BackgroundHealView, ErrorCodeMapExt, HealDoneCh, HealEntryResult,
    HealOpsError, HealResult, HealSequence, HealSequenceStatus, HealSlots, HealSource,
    MAX_UNCONSUMED_HEAL_RESULT_ITEMS, heal_bucket, healing_metric_string, new_heal_state, perform_heal_object,
    wait_for_low_io,
};
use s3lite_time::Timestamp;
use s3lite_types::reloc::api_errors::{ERROR_CODES, ERR_HEAL_ALREADY_RUNNING, ERR_HEAL_INVALID_CLIENT_TOKEN, ERR_HEAL_OVERLAPPING_PATHS, ERR_NONE};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;

#[test]
fn a_healing_metric_is_named_and_a_number_of_no_metric_is_shown_as_it_is() {
    assert_eq!(healing_metric_string(0), "Bucket");
    assert_eq!(healing_metric_string(2), "CheckAbandonedParts");
    assert_eq!(healing_metric_string(9), "healingMetric(9)");
}

#[tokio::test(start_paused = true)]
async fn the_wait_for_a_quiet_node_ends_with_the_load_the_patience_or_at_once() {
    let wait = Duration::from_secs(1);
    wait_for_low_io(0, wait, &|| 100).await;
    wait_for_low_io(5, wait, &|| 1).await;
    let busy = AtomicI64::new(10);
    // the load drops after three looks: the wait ends with it, long before the patience
    wait_for_low_io(5, Duration::from_secs(60), &|| if busy.fetch_sub(3, Ordering::SeqCst) > 5 { 10 } else { 0 }).await;
    // a node that stays busy is waited for as long as the patience says, in ticks and a rest shorter than a tick
    let before = tokio::time::Instant::now();
    wait_for_low_io(5, Duration::from_millis(250), &|| 10).await;
    assert_eq!(before.elapsed(), Duration::from_millis(250));
    // no patience at all: no wait
    let before = tokio::time::Instant::now();
    wait_for_low_io(5, Duration::ZERO, &|| 10).await;
    assert_eq!(before.elapsed(), Duration::ZERO);
}

#[tokio::test]
async fn a_heal_task_without_a_background_sequence_has_nobody_to_ask_and_is_no_failure() {
    let state = new_heal_state(Ctx::background(), false);
    heal_bucket(&state, "bucket", admin_types::HEAL_NORMAL_SCAN).await.unwrap();
    perform_heal_object(&state, "bucket", "object", "", admin_types::HEAL_NORMAL_SCAN).await.unwrap();
}

#[tokio::test]
async fn the_heal_services_of_a_state_that_nobody_installed_are_installed_when_they_are_asked_for() {
    for ask in [
        (|heal: &crate::HealState| drop(heal.all_heal_state())) as fn(&crate::HealState),
        |heal| drop(heal.background_heal_state()),
        |heal| drop(heal.background_heal_routine()),
        |heal| drop(heal.mrf_state()),
    ] {
        let app = AppState::new();
        ask(&app.heal);
    }
}

fn sequence(object: &str, token: &str) -> Arc<HealSequence> {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    let ctx = Ctx::background();
    let (sender, receiver) = mpsc::channel(1);
    let start = Timestamp::from_secs_nanos(1_700_000_000, 0);
    let mut state = crate::background_heal_state();
    state.current_status.summary = crate::HEAL_RUNNING_STATUS.to_string();
    state.current_status.start_time = start;

    Arc::new(HealSequence {
        bucket: "photos".to_string(), object: object.to_string(), report_progress: true,
        start_time: start, client_token: token.to_string(), client_address: "local-client".to_string(),
        force_started: false,
        traverse_and_heal_done_ch: HealDoneCh { tx: parking_lot::Mutex::new(Some(sender)), rx: tokio::sync::Mutex::new(receiver) },
        cancel_ctx: ctx.clone(), ctx, mutex: parking_lot::RwLock::new(state), heal: &app.heal, app,
    })
}

fn result_item(name: &str) -> admin_types::HealResultItem {
    admin_types::HealResultItem { object: name.to_string(), ..Default::default() }
}

#[test]
fn status_paging_validates_the_client_and_preserves_result_indexes_after_draining() {
    let state = new_heal_state(Ctx::background(), false);
    let sequence = sequence("folder", "reader");
    let path = "photos/folder";
    assert!(state.register(&sequence).is_none());
    let (looked_up, exists) = state.get_heal_sequence_by_token("reader");
    assert!(exists && Arc::ptr_eq(&looked_up.unwrap(), &sequence));
    assert!(!state.get_heal_sequence_by_token("unrelated").1);

    sequence.mutex.write().last_sent_result_index = 20;
    sequence.try_push_heal_result_item(result_item("first")).unwrap();
    sequence.try_push_heal_result_item(result_item("second")).unwrap();
    let (denied, code) = state.pop_heal_status_json(path, "unrelated");
    assert_eq!(code, ERR_HEAL_INVALID_CLIENT_TOKEN);
    assert!(denied.is_empty());

    let (bytes, code) = state.pop_heal_status_json(path, "reader");
    assert_eq!(code, ERR_NONE);
    let page: HealSequenceStatus = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(page.start_time, sequence.start_time);
    assert_eq!(page.summary, "running");
    assert_eq!(page.items.iter().map(|item| (item.result_index, item.object.as_str())).collect::<Vec<_>>(), [(21, "first"), (22, "second")]);
    let (empty, _) = state.pop_heal_status_json(path, "reader");
    assert!(serde_json::from_slice::<HealSequenceStatus>(&empty).unwrap().items.is_empty());

    sequence.try_push_heal_result_item(result_item("next")).unwrap();
    let (next, _) = state.pop_heal_status_json(path, "reader");
    assert_eq!(serde_json::from_slice::<HealSequenceStatus>(&next).unwrap().items[0].result_index, 23);
    let (missing, code) = state.pop_heal_status_json("photos/unknown", "reader");
    assert_eq!(code, ERR_NONE);
    assert_eq!(serde_json::from_slice::<HealSequenceStatus>(&missing).unwrap().summary, "finished");
}

#[test]
fn overlapping_paths_refuse_active_heals_and_can_be_registered_after_completion() {
    let state = new_heal_state(Ctx::background(), false);
    let parent = sequence("folder", "parent");
    let child = sequence("folder/item", "child");
    assert!(state.register(&parent).is_none());
    let (_, error, message) = state.refusal_if_running(&parent).unwrap();
    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_HEAL_ALREADY_RUNNING).code);
    assert!(message.contains("local-client") && message.contains("token is parent"));
    let (_, error, message) = state.register(&child).unwrap();
    assert_eq!(error.code, ERROR_CODES.to_api_err(ERR_HEAL_OVERLAPPING_PATHS).code);
    assert!(message.ends_with("photos/folder"));
    assert!(!state.get_heal_sequence("photos/folder/item").1);

    let ended = Timestamp::from_secs_nanos(1_700_000_010, 0);
    parent.mutex.write().end_time = Some(ended);
    assert_eq!(parent.end_time(), Some(ended));
    assert!(parent.has_ended());
    assert!(state.refusal_if_running(&parent).is_none());
    assert!(state.register(&child).is_none());
    assert!(state.get_heal_sequence("photos/folder/item").1);
}

#[test]
fn background_progress_returns_independent_counter_snapshots_by_item_type() {
    let state = new_heal_state(Ctx::background(), false);
    let view = BackgroundHealProgress(state.clone());
    assert!(!view.is_running());
    assert!(view.last_heal_activity().is_none());
    assert!(view.scanned_items().is_empty() && view.healed_items().is_empty() && view.failed_items().is_empty());

    let sequence = sequence("", crate::BG_HEALING_UUID);
    let activity = Timestamp::from_secs_nanos(1_700_000_003, 0);
    {
        let mut state = sequence.mutex.write();
        state.last_heal_activity = Some(activity);
        state.scanned_items_map.extend([(admin_types::HEAL_ITEM_BUCKET, 2), (admin_types::HEAL_ITEM_OBJECT, 7)]);
        state.healed_items_map.insert(admin_types::HEAL_ITEM_OBJECT, 5);
        state.heal_failed_items_map.insert(admin_types::HEAL_ITEM_OBJECT, 2);
        state.end_time = Some(activity);
    }
    assert!(state.register(&sequence).is_none());

    assert!(view.is_running());
    assert!(!sequence.has_ended(), "the background sequence remains available");
    assert_eq!(view.last_heal_activity(), Some(activity));
    assert_eq!(sequence.get_scanned_items_count(), 9);
    assert_eq!(view.scanned_items()[&admin_types::HEAL_ITEM_BUCKET], 2);
    assert_eq!(view.failed_items()[&admin_types::HEAL_ITEM_OBJECT], 2);
    let mut snapshot = view.healed_items();
    assert_eq!(snapshot.remove(&admin_types::HEAL_ITEM_OBJECT), Some(5));
    assert_eq!(view.healed_items()[&admin_types::HEAL_ITEM_OBJECT], 5);
}

#[test]
fn heal_result_detail_keeps_task_errors_unless_the_drive_state_shows_quorum_loss() {
    let render = |ok_drives, data, parity, err| {
        let mut item = result_item("image.jpg");
        item.data_blocks = data;
        item.parity_blocks = parity;
        item.after.drives = (0..4).map(|index| admin_types::HealDriveInfo {
            state: if index < ok_drives { admin_types::DRIVE_STATE_OK } else { admin_types::DRIVE_STATE_OFFLINE }.to_string(),
            ..Default::default()
        }).collect();
        HealSequence::heal_result_item(HealResult { result: item, err }, admin_types::HEAL_ITEM_OBJECT)
    };
    let result = render(1, 4, 2, Some(anyhow::anyhow!("repair failed")));
    assert_eq!(result.type_, admin_types::HEAL_ITEM_OBJECT);
    assert_eq!(result.object, "image.jpg");
    assert_eq!(result.detail, "quorum loss - expected 2 minimum, got drive states in OK 1");
    assert_eq!(render(2, 4, 2, Some(anyhow::anyhow!("repair failed"))).detail, "repair failed");
    assert_eq!(render(0, 2, 2, Some(anyhow::anyhow!("repair failed"))).detail, "repair failed");
    assert!(render(4, 4, 0, None).detail.is_empty());
}

fn fill_result_buffer(sequence: &HealSequence) {
    for _ in 0..MAX_UNCONSUMED_HEAL_RESULT_ITEMS {
        sequence.try_push_heal_result_item(result_item("buffered")).unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn a_full_result_buffer_keeps_the_pending_item_until_the_client_reads() {
    let state = new_heal_state(Ctx::background(), false);
    let sequence = sequence("folder", "client");
    assert!(state.register(&sequence).is_none());
    fill_result_buffer(&sequence);
    let pending = result_item("after-full");
    assert_eq!(sequence.try_push_heal_result_item(pending.clone()).unwrap_err(), pending);
    let push = sequence.push_heal_result_item(pending);
    tokio::pin!(push);
    assert!(futures::poll!(push.as_mut()).is_pending());

    let (page, _) = state.pop_heal_status_json("photos/folder", "client");
    let page: HealSequenceStatus = serde_json::from_slice(&page).unwrap();
    assert_eq!(page.items.len(), MAX_UNCONSUMED_HEAL_RESULT_ITEMS);
    push.await.unwrap();

    let status = sequence.mutex.read();
    assert_eq!(status.current_status.items.len(), 1);
    assert_eq!(status.current_status.items[0].object, "after-full");
    assert_eq!(status.current_status.items[0].result_index, MAX_UNCONSUMED_HEAL_RESULT_ITEMS as i64 + 1);
}

#[tokio::test(start_paused = true)]
async fn a_blocked_result_reports_distinct_stop_and_idle_timeout_errors() {
    let stopped = sequence("stopped", "client");
    fill_result_buffer(&stopped);
    let push = stopped.push_heal_result_item(result_item("disallowed"));
    tokio::pin!(push);
    assert!(futures::poll!(push.as_mut()).is_pending());
    assert!(!stopped.is_quitting());
    stopped.stop();
    stopped.stop();
    assert!(stopped.is_quitting());
    let error = push.await.unwrap_err();
    assert_eq!(error.downcast_ref::<HealOpsError>(), Some(&HealOpsError::HealStopSignalled));
    assert_eq!(stopped.mutex.read().current_status.items.len(), MAX_UNCONSUMED_HEAL_RESULT_ITEMS);

    let idle = sequence("idle", "client");
    fill_result_buffer(&idle);
    let push = idle.push_heal_result_item(result_item("timed out"));
    tokio::pin!(push);
    assert!(futures::poll!(push.as_mut()).is_pending());
    tokio::time::advance(crate::HEAL_UNCONSUMED_TIMEOUT).await;
    let error = push.await.unwrap_err();
    assert_eq!(error.downcast_ref::<HealOpsError>(), Some(&HealOpsError::HealIdleTimeout));
    assert_eq!(idle.mutex.read().current_status.items.len(), MAX_UNCONSUMED_HEAL_RESULT_ITEMS);
}

#[tokio::test]
async fn a_stopped_sequence_does_not_wait_for_an_unreported_result_or_change_counters() {
    let sequence = sequence("folder", "client");
    let (_response, receiver) = mpsc::channel(1);
    sequence.stop();

    sequence.report_heal_result(admin_types::HEAL_ITEM_OBJECT, receiver).await.unwrap();

    assert!(sequence.get_healed_items_map().is_empty());
    assert!(sequence.get_heal_failed_items_map().is_empty());
    assert!(sequence.mutex.read().current_status.items.is_empty());
    assert!(sequence.last_heal_activity().is_none());
}

#[test]
fn heal_tasks_use_the_source_override_or_keep_the_sequence_options_with_normal_scan() {
    let sequence = sequence("folder", "client");
    let settings = admin_types::HealOpts { recursive: true, scan_mode: admin_types::HEAL_DEEP_SCAN, ..Default::default() };
    sequence.mutex.write().settings = settings;
    let mut source = HealSource { bucket: "photos".to_string(), object: "image.jpg".to_string(), version_id: "fixed-version".to_string(), ..Default::default() };
    let task = sequence.heal_task_for(&source);
    assert_eq!((task.bucket.as_str(), task.object.as_str(), task.version_id.as_str()), ("photos", "image.jpg", "fixed-version"));
    assert!(task.opts.recursive);
    assert_eq!(task.opts.scan_mode, admin_types::HEAL_NORMAL_SCAN);
    assert!(task.resp_ch.is_none());

    let override_opts = admin_types::HealOpts { dry_run: true, scan_mode: admin_types::HEAL_DEEP_SCAN, ..Default::default() };
    source.opts = Some(override_opts.clone());
    assert_eq!(sequence.heal_task_for(&source).opts, override_opts);

    let finished = HealEntryResult::done("image.jpg".to_string());
    assert!(finished.entry_done);
    assert_eq!(finished.name, "image.jpg");
    let repaired = HealEntryResult::success(12);
    let failed = HealEntryResult::failure(5);
    let skipped = HealEntryResult::skipped(3);
    assert_eq!((repaired.bytes, repaired.success, repaired.skipped), (12, true, false));
    assert_eq!((failed.bytes, failed.success, failed.skipped), (5, false, false));
    assert_eq!((skipped.bytes, skipped.success, skipped.skipped), (3, false, true));
}

#[tokio::test(start_paused = true)]
async fn stopping_a_running_sequence_waits_for_completion_and_removes_only_that_path() {
    let state = new_heal_state(Ctx::background(), false);
    let stopping = sequence("albums", "local-token");
    let other = sequence("archive", "other-token");
    assert!(state.register(&stopping).is_none());
    assert!(state.register(&other).is_none());

    let path = "photos/albums";
    let mut stop = Box::pin(state.stop_heal_sequence(stopping.app.host_ports(), path));
    assert!(futures::poll!(&mut stop).is_pending());
    assert!(stopping.is_quitting());
    assert!(state.get_heal_sequence(path).1);
    assert!(!other.is_quitting());

    stopping.mutex.write().end_time = Some(Timestamp::from_secs_nanos(1_700_000_010, 0));
    let (body, error) = stop.await;
    assert_eq!(error, *crate::NO_ERROR);
    let reply: admin_types::HealStopSuccess = serde_json::from_slice(&body).unwrap();
    assert_eq!(reply.client_token, "local-token");
    assert_eq!(reply.client_address, "local-client");
    assert_eq!(reply.start_time, stopping.start_time);
    assert!(!state.get_heal_sequence(path).1);
    assert!(Arc::ptr_eq(&state.get_heal_sequence("photos/archive").0.unwrap(), &other));
}

#[tokio::test]
async fn distributed_stop_reply_includes_the_local_proxy_index() {
    use s3lite_types::cmd::{Endpoint, ProxyEndpoint};
    use std::sync::atomic::Ordering;

    let state = new_heal_state(Ctx::background(), false);
    let sequence = sequence("archive", "cluster-token");
    let node = &sequence.app.cells.rt;
    node.is_dist_erasure.store(true, Ordering::SeqCst);
    node.proxy_endpoints.write().extend([false, true].map(|is_local| ProxyEndpoint {
        endpoint: Endpoint { is_local, ..Default::default() },
        transport: None,
    }));
    sequence.mutex.write().end_time = Some(Timestamp::from_secs_nanos(1_700_000_010, 0));
    assert!(state.register(&sequence).is_none());

    let (body, error) = state.stop_heal_sequence(sequence.app.host_ports(), "photos/archive").await;
    assert_eq!(error, *crate::NO_ERROR);
    let reply: admin_types::HealStopSuccess = serde_json::from_slice(&body).unwrap();
    assert_eq!(reply.client_token, "cluster-token:1");
    assert_eq!(reply.start_time, sequence.start_time);
    assert!(sequence.is_quitting());
    assert!(!state.get_heal_sequence_by_token("cluster-token").1);
}

#[test]
fn local_heal_queue_excludes_active_disks_and_removes_only_the_retired_tracker() {
    use s3lite_ports::cmd::HealingTracker;
    use s3lite_types::cmd::Endpoint;

    let state = new_heal_state(Ctx::background(), false);
    let disk = |path: &str| {
        let mut endpoint = Endpoint::default();
        endpoint.url.path = path.to_string();
        endpoint
    };
    let first = disk("/first");
    let second = disk("/second");
    state.push_heal_local_disks(&[first.clone(), second.clone()]);
    for (id, endpoint) in [("first", &first), ("second", &second)] {
        state.update_heal_status(&HealingTracker {
            id: id.to_string(),
            endpoint: endpoint.string(),
            ..Default::default()
        });
    }
    state.set_disk_healing_status(first.clone(), true);

    assert_eq!(state.get_heal_local_disk_endpoints().0, [second.clone()]);
    assert_eq!(state.get_local_healing_disks().len(), 2);
    state.pop_heal_local_disks(&[first]);
    let remaining = state.get_local_healing_disks();
    assert_eq!(state.get_heal_local_disk_endpoints().0, [second]);
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining["/second"].id, "second");
}

#[tokio::test]
async fn queued_meta_callback_and_object_heal_report_a_stopped_sequence() {
    let sequence = sequence("folder", "stopped");
    let callback = sequence.queue_meta_heal_callback();
    sequence.stop();

    let error = callback("photos".into(), "folder/index".into(), "v1".into(), admin_types::HEAL_DEEP_SCAN)
        .await
        .unwrap_err();
    assert_eq!(error.downcast_ref::<HealOpsError>(), Some(&HealOpsError::HealStopSignalled));

    let error = sequence.perform_heal_object("photos", "folder/item", "v2", admin_types::HEAL_NORMAL_SCAN)
        .await
        .unwrap_err();
    assert_eq!(error.downcast_ref::<HealOpsError>(), Some(&HealOpsError::HealStopSignalled));
    assert_eq!(sequence.get_scanned_items_count(), 0);
}
