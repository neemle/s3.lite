use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types;
use s3lite_services::admin_types::{HealOpts, HealResultItem};
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;
use crate::heal_sequences::constants::BACKGROUND_HEAL_TOKEN;
use crate::heal_sequences::sequence_are::{bare_app, finished, healed, request, sequence_of, serve_heal_tasks, status_of};

#[tokio::test(start_paused = true)]
async fn a_result_nobody_consumes_for_a_day_ends_the_sequence() {
    let app = bare_app();
    let sequence = sequence_of(app, "bucket", "", "token", true);
    for _ in 0..MAX_UNCONSUMED_HEAL_RESULT_ITEMS {
        sequence.push_heal_result_item(HealResultItem::default()).await.unwrap();
    }
    let outcome = sequence.push_heal_result_item(HealResultItem::default()).await;
    assert!(s3lite_errkit::has(&outcome.unwrap_err(), &HealOpsError::HealIdleTimeout));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_without_waiting_is_queued_when_there_is_room_and_dropped_when_there_is_none() {
    let app = bare_app();
    let sequence = sequence_of(app, "bucket", "", "token", true);
    let source = |object: &str| HealSource { bucket: "bucket".into(), object: object.into(), no_wait: true, ..Default::default() };
    sequence.queue_heal_task(source("first"), admin_types::HEAL_ITEM_OBJECT).await.unwrap();
    sequence.queue_heal_task(source("second"), admin_types::HEAL_ITEM_OBJECT).await.unwrap();
    assert_eq!(sequence.get_scanned_items_map()[&admin_types::HEAL_ITEM_OBJECT], 2);
    let routine = app.heal.background_heal_routine();
    let mut receiver = routine.tasks_rx.lock().await;
    let task = receiver.try_recv().expect("the first task is queued");
    assert_eq!((task.object.as_str(), task.opts.scan_mode), ("first", admin_types::HEAL_NORMAL_SCAN));
    assert!(task.resp_ch.is_none());
    assert!(receiver.try_recv().is_err(), "the second found the queue full and was left to a later heal");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_with_options_keeps_them_and_a_task_without_gets_the_normal_scan() {
    let app = bare_app();
    let sequence = sequence_of(app, "bucket", "", "token", true);
    let options = HealOpts { scan_mode: admin_types::HEAL_DEEP_SCAN, remove: true, ..Default::default() };
    let source = HealSource { bucket: "bucket".into(), object: "o".into(), version_id: "v1".into(), no_wait: true, opts: Some(options) };
    sequence.queue_heal_task(source, admin_types::HEAL_ITEM_OBJECT).await.unwrap();
    let task = app.heal.background_heal_routine().tasks_rx.lock().await.try_recv().unwrap();
    assert_eq!((task.version_id.as_str(), task.opts.scan_mode, task.opts.remove), ("v1", admin_types::HEAL_DEEP_SCAN, true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_healed_item_is_reported_to_the_client_and_a_failed_one_with_its_error() {
    let app = bare_app();
    let worker = serve_heal_tasks(app, |task| {
        if task.object == "bad" {
            HealResult { result: HealResultItem::default(), err: Some(anyhow!("disk fell over")) }
        } else {
            healed(task)
        }
    });
    let sequence = sequence_of(app, "bucket", "", "token", true);
    let source = |object: &str| HealSource { bucket: "bucket".into(), object: object.into(), ..Default::default() };
    sequence.queue_heal_task(source("good"), admin_types::HEAL_ITEM_OBJECT).await.unwrap();
    sequence.queue_heal_task(source("bad"), admin_types::HEAL_ITEM_OBJECT).await.unwrap();
    assert_eq!(sequence.get_healed_items_map()[&admin_types::HEAL_ITEM_OBJECT], 1);
    assert_eq!(sequence.get_heal_failed_items_map()[&admin_types::HEAL_ITEM_OBJECT], 1);
    let items = status_of(&sequence).items;
    assert_eq!(items.len(), 2);
    assert_eq!((items[0].object.as_str(), items[0].type_.clone()), ("good", admin_types::HEAL_ITEM_OBJECT));
    assert!(items[0].detail.is_empty());
    assert_eq!(items[1].detail, "disk fell over");
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_item_that_lost_the_quorum_says_so_in_its_detail() {
    let app = bare_app();
    let drive = |state: &str| admin_types::HealDriveInfo { state: state.to_string(), ..Default::default() };
    let lost = HealResultItem {
        parity_blocks: 2,
        data_blocks: 4,
        after: admin_types::HealResultDrives { drives: vec![drive(admin_types::DRIVE_STATE_OK), drive("offline"), drive("offline"), drive("offline")] },
        ..Default::default()
    };
    let enough = HealResultItem {
        parity_blocks: 2,
        data_blocks: 4,
        after: admin_types::HealResultDrives { drives: vec![drive(admin_types::DRIVE_STATE_OK), drive(admin_types::DRIVE_STATE_OK), drive("offline")] },
        ..Default::default()
    };
    let no_parity = HealResultItem { parity_blocks: 0, data_blocks: 4, ..Default::default() };
    let not_more_data = HealResultItem { parity_blocks: 2, data_blocks: 2, ..Default::default() };
    let replies = Arc::new(parking_lot::Mutex::new(vec![no_parity, not_more_data, enough, lost]));
    let worker = serve_heal_tasks(app, move |_| HealResult { result: replies.lock().pop().unwrap(), err: None });
    let sequence = sequence_of(app, "bucket", "", "token", true);
    for object in ["lost", "enough", "equal", "none"] {
        sequence.queue_heal_task(HealSource { bucket: "bucket".into(), object: object.into(), ..Default::default() }, admin_types::HEAL_ITEM_OBJECT).await.unwrap();
    }
    let items = status_of(&sequence).items;
    assert_eq!(items[0].detail, "quorum loss - expected 2 minimum, got drive states in OK 1");
    assert!(items[1].detail.is_empty() && items[2].detail.is_empty() && items[3].detail.is_empty());
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn without_progress_reports_only_a_failure_is_an_error_and_a_skipped_item_is_none() {
    let app = bare_app();
    let worker = serve_heal_tasks(app, |task| match task.object.as_str() {
        "failing" => HealResult { result: HealResultItem::default(), err: Some(anyhow!("cannot heal")) },
        _ => healed(task),
    });
    let sequence = sequence_of(app, "bucket", "", "token", false);
    let source = |bucket: &str, object: &str| HealSource { bucket: bucket.into(), object: object.into(), ..Default::default() };
    sequence.queue_heal_task(source("bucket", "fine"), admin_types::HEAL_ITEM_OBJECT).await.unwrap();
    assert!(status_of(&sequence).items.is_empty(), "no items are reported");
    let failure = sequence.queue_heal_task(source("bucket", "failing"), admin_types::HEAL_ITEM_OBJECT).await.unwrap_err();
    assert_eq!(failure.to_string(), "cannot heal");
    worker.abort();

    // the heal routine itself answers a task of no bucket with "skip": that is not a failure of the sequence
    let app = bare_app();
    let routine = app.heal.background_heal_routine().clone();
    let objects = TestServer::start("heal-skip").await.objects();
    let workers = tokio::spawn({
        let (ctx, routine) = (Ctx::background(), routine.clone());
        async move { routine.add_worker(&ctx, objects, None).await }
    });
    let sequence = sequence_of(app, "", "", "token", false);
    sequence.queue_heal_task(source("", ""), admin_types::HEAL_ITEM_BUCKET).await.unwrap();
    assert_eq!(sequence.get_heal_failed_items_map()[&admin_types::HEAL_ITEM_BUCKET], 1);
    workers.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sequence_that_is_stopped_does_not_wait_for_room_or_for_an_answer() {
    let app = bare_app();
    let sequence = sequence_of(app, "bucket", "", "token", true);
    let source = || HealSource { bucket: "bucket".into(), object: "o".into(), ..Default::default() };

    // no worker answers: the task is queued and the sequence waits for the answer until it is stopped
    let waiting = tokio::spawn({
        let sequence = sequence.clone();
        async move { sequence.queue_heal_task(source(), admin_types::HEAL_ITEM_OBJECT).await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    sequence.stop();
    tokio::time::timeout(Duration::from_secs(10), waiting).await.unwrap().unwrap().unwrap();

    // the queue holds that task still and a second one finds no room: stopping lets it go
    let sequence = sequence_of(app, "bucket", "", "token", true);
    let blocked = tokio::spawn({
        let sequence = sequence.clone();
        async move { sequence.queue_heal_task(source(), admin_types::HEAL_ITEM_OBJECT).await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    sequence.stop();
    tokio::time::timeout(Duration::from_secs(10), blocked).await.unwrap().unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_sequence_does_not_traverse() {
    let server = TestServer::start("heal-quit").await;
    let sequence = sequence_of(server.app, "", "", "token", true);
    sequence.stop();
    let quitting = |outcome: Result<()>| s3lite_errkit::has(&outcome.unwrap_err(), &HealOpsError::HealStopSignalled);
    assert!(quitting(sequence.heal_buckets(server.objects()).await));
    assert!(quitting(sequence.perform_heal_object("bucket", "object", "", admin_types::HEAL_NORMAL_SCAN).await));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sequence_heals_the_buckets_and_objects_of_the_server() {
    let server = TestServer::start("heal-run").await;
    server.make_bucket("alpha").await;
    server.make_bucket("beta").await;
    server.put_object("alpha", "one", b"first").await;
    server.put_object("alpha", "two", b"second").await;
    let worker = serve_heal_tasks(server.app, healed);
    let sequence = new_heal_sequence(server.app, Ctx::background(), request("alpha", "", false));
    sequence.clone().heal_sequence_start(server.objects()).await;
    finished(&sequence).await;
    let status = status_of(&sequence);
    assert_eq!(status.summary, "finished");
    assert_eq!(sequence.get_scanned_items_map()[&admin_types::HEAL_ITEM_BUCKET], 1);
    assert_eq!(sequence.get_scanned_items_map()[&admin_types::HEAL_ITEM_OBJECT], 2);
    assert_eq!(sequence.get_healed_items_map()[&admin_types::HEAL_ITEM_OBJECT], 2);
    let objects: Vec<&str> = status.items.iter().filter(|item| item.type_ == admin_types::HEAL_ITEM_OBJECT).map(|item| item.object.as_str()).collect();
    assert_eq!(objects.len(), 2);
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_site_wide_sequence_heals_the_meta_data_and_every_bucket() {
    let server = TestServer::start("heal-site").await;
    server.make_bucket("alpha").await;
    server.make_bucket("beta").await;
    let worker = serve_heal_tasks(server.app, healed);
    let sequence = new_heal_sequence(server.app, Ctx::background(), request("", "", false));
    sequence.clone().heal_sequence_start(server.objects()).await;
    finished(&sequence).await;
    assert_eq!(status_of(&sequence).summary, "finished");
    assert!(sequence.get_scanned_items_map().get(&admin_types::HEAL_ITEM_BUCKET_METADATA).copied().unwrap_or(0) > 0, "the meta data is healed first");
    assert_eq!(sequence.get_scanned_items_map()[&admin_types::HEAL_ITEM_BUCKET], 2);
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sequence_that_cannot_traverse_ends_stopped_with_the_failure() {
    let server = TestServer::start("heal-fail").await;
    server.make_bucket("alpha").await;
    // the heal routine of a state of its own: the server has workers on its own routine that would answer first
    let routine_state = bare_app();
    let worker = serve_heal_tasks(routine_state, |_| HealResult { result: HealResultItem::default(), err: Some(anyhow!("cannot heal")) });
    // a sequence that reports no progress is failed by the first task that fails
    let sequence = sequence_of(routine_state, "alpha", "", "token", false);
    sequence.clone().heal_sequence_start(server.objects()).await;
    finished(&sequence).await;
    let status = status_of(&sequence);
    assert_eq!(status.summary, "stopped");
    assert_eq!(status.failure_detail, "cannot heal");
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sequence_that_is_stopped_while_it_runs_finishes() {
    let server = TestServer::start("heal-stop").await;
    server.make_bucket("alpha").await;
    // the heal routine of a state of its own has no worker, so the traversal waits for an answer
    let routine_state = bare_app();
    let sequence = sequence_of(routine_state, "alpha", "", "token", true);
    let running = tokio::spawn({
        let (sequence, objects) = (sequence.clone(), server.objects());
        async move { sequence.heal_sequence_start(objects).await }
    });
    tokio::time::sleep(Duration::from_millis(300)).await;
    sequence.stop();
    tokio::time::timeout(Duration::from_secs(30), running).await.expect("the sequence stops").unwrap();
    assert!(sequence.has_ended());
    assert_eq!(status_of(&sequence).summary, "finished");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_end_of_a_traversal_is_signaled_once() {
    let app = bare_app();
    let sequence = sequence_of(app, "", "", BACKGROUND_HEAL_TOKEN, true);
    let objects = TestServer::start("heal-twice").await.objects();
    sequence.traverse_and_heal(objects.clone()).await;
    // the sender is gone after the first end: a second traversal has nobody to tell
    sequence.traverse_and_heal(objects).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_meta_data_of_a_stopped_sequence_is_not_queued() {
    let app = bare_app();
    let sequence = sequence_of(app, "", "", "token", true);
    sequence.stop();
    let refused = sequence.queue_meta_heal_task("bucket".into(), "object".into(), String::new()).await.unwrap_err();
    assert!(s3lite_errkit::has(&refused, &HealOpsError::HealStopSignalled));
}
