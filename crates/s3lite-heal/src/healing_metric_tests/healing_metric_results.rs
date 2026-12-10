use super::*;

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
