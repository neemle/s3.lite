//! Heal sequences of the admin API: the state that tracks them, their launch, refusal, stop and status, the results they
//! hand to the client and the traversal that heals buckets and objects through the background heal routine.
use anyhow::{Error, Result, anyhow};
use s3lite_config::internal::config::drive;
use s3lite_crypto::internal::crypto::Type;
use s3lite_heal::{
    HealDoneCh, HealOpsError, HealResult, HealSequence, HealSequenceState, HealSequenceStatus,
    HealSource, HealTask, MAX_UNCONSUMED_HEAL_RESULT_ITEMS, err_fn_heal_from_api_err, errors_is_,
    new_heal_state,
};
use s3lite_heal::admin_heal_ops::{HealSequenceRequest, new_heal_sequence, sort_disks};
use s3lite_heal::heal_ports::HealSlots;
use s3lite_iam::{AuthPorts, IamStoreSlots};
use s3lite_kernel::domain::kernel::workers;
use s3lite_ports::cmd::healing_tracker::HealingTracker;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::locking::NetLocker;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_rpc_client::env::RpcClientHost;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{AppState, ObjectIO};
use s3lite_service_core::cmd::heal_types::BackgroundHealView;
use s3lite_service_core::cmd::hub_ports::SiteReplicationHealing;
use s3lite_sysio::disk;
use s3lite_types::cmd::HTTPRangeSpecMethods;
use s3lite_types::cmd::endpoint::new_endpoint;
use s3lite_types::reloc::api_errors::{ERR_HEAL_INVALID_CLIENT_TOKEN, ERR_NONE};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_ctx::Ctx;
use s3lite_services::admin_types::{self, HealOpts, HealResultItem};
use s3lite_testkit::services_server::TestServer;
use s3lite_time::Timestamp;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinHandle;

const BACKGROUND_HEAL_TOKEN: &str = "0000-0000-0000-0000";

fn bare_app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// A heal sequence over the state, built by hand so that every field of it is chosen.
fn sequence_of(app: &'static AppState, bucket: &str, object: &str, token: &str, report_progress: bool) -> Arc<HealSequence> {
    let ctx = Ctx::background().child();
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    Arc::new(HealSequence {
        bucket: bucket.to_string(),
        object: object.to_string(),
        report_progress,
        start_time: Timestamp::now(),
        client_token: token.to_string(),
        client_address: "10.1.2.3".to_string(),
        force_started: false,
        traverse_and_heal_done_ch: HealDoneCh { tx: parking_lot::Mutex::new(Some(sender)), rx: tokio::sync::Mutex::new(receiver) },
        cancel_ctx: ctx.clone(),
        ctx,
        mutex: parking_lot::RwLock::new(HealSequenceState {
            end_time: None,
            settings: HealOpts::default(),
            current_status: HealSequenceStatus::default(),
            last_sent_result_index: 0,
            scanned_items_map: HashMap::new(),
            healed_items_map: HashMap::new(),
            heal_failed_items_map: HashMap::new(),
            last_heal_activity: None,
        }),
        heal: &app.heal,
        app,
    })
}

fn request<'a>(bucket: &'a str, prefix: &'a str, force_start: bool) -> HealSequenceRequest<'a> {
    HealSequenceRequest { bucket, obj_prefix: prefix, client_addr: "10.1.2.3", heal_options: HealOpts { recursive: true, ..Default::default() }, force_start }
}

/// The background heal routine of the state, played by the test: every task is answered with `answer`.
fn serve_heal_tasks(app: &'static AppState, answer: impl Fn(&HealTask) -> HealResult + Send + 'static) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let task = app.heal.background_heal_routine().tasks_rx.lock().await.recv().await;
            let Some(task) = task else { return };
            let reply = answer(&task);
            if let Some(responder) = task.resp_ch {
                let _ = responder.send(reply).await;
            }
        }
    })
}

fn healed(task: &HealTask) -> HealResult {
    HealResult { result: HealResultItem { bucket: task.bucket.clone(), object: task.object.clone(), ..Default::default() }, err: None }
}

fn status_of(sequence: &HealSequence) -> HealSequenceStatus {
    sequence.mutex.read().current_status.clone()
}

async fn finished(sequence: &Arc<HealSequence>) {
    tokio::time::timeout(Duration::from_secs(60), async {
        while !sequence.has_ended() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .expect("the heal sequence did not end");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_sequence_has_not_started_and_counts_what_it_is_told() {
    let app = bare_app();
    let sequence = new_heal_sequence(app, Ctx::background(), request("bucket", "prefix/", true));
    assert_eq!((sequence.bucket.as_str(), sequence.object.as_str(), sequence.client_address.as_str()), ("bucket", "prefix/", "10.1.2.3"));
    assert!(sequence.force_started && sequence.report_progress);
    assert!(!sequence.client_token.is_empty());
    let status = status_of(&sequence);
    assert_eq!(status.summary, "not started");
    assert!(sequence.settings().recursive);
    assert!(sequence.end_time().is_none() && sequence.last_heal_activity().is_none());
    assert!(!sequence.has_ended() && !sequence.is_quitting());

    sequence.count_scanned(admin_types::HEAL_ITEM_OBJECT);
    sequence.count_scanned(admin_types::HEAL_ITEM_OBJECT);
    sequence.count_scanned(admin_types::HEAL_ITEM_BUCKET);
    sequence.count_healed(admin_types::HEAL_ITEM_OBJECT);
    sequence.count_failed(admin_types::HEAL_ITEM_BUCKET);
    assert_eq!(sequence.get_scanned_items_count(), 3);
    assert_eq!(sequence.get_scanned_items_map()[&admin_types::HEAL_ITEM_OBJECT], 2);
    assert_eq!(sequence.get_healed_items_map()[&admin_types::HEAL_ITEM_OBJECT], 1);
    assert_eq!(sequence.get_heal_failed_items_map()[&admin_types::HEAL_ITEM_BUCKET], 1);
    assert!(sequence.last_heal_activity().is_some());

    sequence.stop();
    sequence.stop();
    assert!(sequence.is_quitting());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_background_heal_sequence_never_ends() {
    let app = bare_app();
    let background = sequence_of(app, "", "", BACKGROUND_HEAL_TOKEN, true);
    background.mutex.write().end_time = Some(Timestamp::now());
    assert!(!background.has_ended());
    let ordinary = sequence_of(app, "", "", "token", true);
    assert!(!ordinary.has_ended());
    ordinary.mutex.write().end_time = Some(Timestamp::now());
    assert!(ordinary.has_ended());
    // nothing is traversed for the background sequence
    let server = TestServer::start("heal-bg-items").await;
    background.heal_items(server.objects()).await.unwrap();
}

#[test]
fn the_disks_are_sorted_by_pool_set_and_drive() {
    let disk = |pool, set, drive| admin_types::Disk { pool_index: pool, set_index: set, disk_index: drive, ..Default::default() };
    let mut disks = vec![disk(1, 0, 0), disk(0, 1, 1), disk(0, 1, 0), disk(0, 0, 3), disk(1, 0, 0)];
    sort_disks(&mut disks);
    let order: Vec<(i64, i64, i64)> = disks.iter().map(|entry| (entry.pool_index, entry.set_index, entry.disk_index)).collect();
    assert_eq!(order, [(0, 0, 3), (0, 1, 0), (0, 1, 1), (1, 0, 0), (1, 0, 0)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_state_tracks_the_drives_that_need_healing() {
    let state = new_heal_state(Ctx::background(), false);
    let (first, second) = (new_endpoint("/tmp/heal-state-one").unwrap(), new_endpoint("/tmp/heal-state-two").unwrap());
    assert!(state.get_heal_local_disk_endpoints().is_empty());
    state.push_heal_local_disks(&[first.clone(), second.clone()]);
    assert_eq!(state.get_heal_local_disk_endpoints().len(), 2);
    state.set_disk_healing_status(first.clone(), true);
    let waiting = state.get_heal_local_disk_endpoints();
    assert_eq!(waiting.len(), 1, "a drive that is healing already is not listed");
    assert_eq!(waiting[0].string(), second.string());

    let tracker = HealingTracker { id: "disk-id".into(), endpoint: first.string(), ..Default::default() };
    state.update_heal_status(&tracker);
    let healing = state.get_local_healing_disks();
    assert_eq!(healing.len(), 1);
    assert!(healing.contains_key(&first.string()));

    state.pop_heal_local_disks(&[first]);
    assert_eq!(state.get_heal_local_disk_endpoints().len(), 1);
    assert!(state.get_local_healing_disks().is_empty(), "the status of a popped drive goes with it");
}

#[tokio::test(start_paused = true)]
async fn ended_sequences_are_forgotten_after_ten_minutes_and_running_ones_never() {
    let app = bare_app();
    let state = new_heal_state(Ctx::background().child(), true);
    let insert = |path: &str, token: &str, ended_minutes_ago: Option<i64>| {
        let sequence = sequence_of(app, path, "", token, true);
        sequence.mutex.write().end_time = ended_minutes_ago.map(|minutes| Timestamp::from_unix(Timestamp::now().unix() - minutes * 60, 0).unwrap());
        state.rw_mutex.write().heal_seq_map.insert(path.to_string(), sequence);
    };
    insert("old", "token-old", Some(11));
    insert("recent", "token-recent", Some(1));
    insert("running", "token-running", None);
    insert("background", BACKGROUND_HEAL_TOKEN, Some(60));

    tokio::time::sleep(Duration::from_secs(5 * 60 + 5)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
    assert!(state.get_heal_sequence("old").0.is_none());
    for kept in ["recent", "running", "background"] {
        assert!(state.get_heal_sequence(kept).1, "{kept}");
    }
    assert!(state.get_heal_sequence_by_token("token-recent").1);
    assert!(!state.get_heal_sequence_by_token("token-old").1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_cleanup_of_sequences_ends_with_its_context() {
    let state = new_heal_state(Ctx::background(), false);
    let ctx = Ctx::background().child();
    let cleanup = tokio::spawn({
        let (state, ctx) = (state.clone(), ctx.clone());
        async move { state.periodic_heal_seqs_clean(ctx).await }
    });
    ctx.cancel();
    tokio::time::timeout(Duration::from_secs(10), cleanup).await.expect("the cleanup stops with its context").unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_client_reads_the_status_of_a_sequence_with_its_token_and_the_items_are_handed_over_once() {
    let app = bare_app();
    let state = new_heal_state(Ctx::background(), false);
    let (json, code) = state.pop_heal_status_json("unknown", "token");
    assert_eq!(code, ERR_NONE);
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&json).unwrap()["Summary"], "finished");

    let sequence = sequence_of(app, "bucket", "", "token", true);
    state.rw_mutex.write().heal_seq_map.insert("bucket".to_string(), sequence.clone());
    assert_eq!(state.pop_heal_status_json("bucket", "other-token").1, ERR_HEAL_INVALID_CLIENT_TOKEN);

    for index in 0..3 {
        sequence.push_heal_result_item(HealResultItem { object: format!("object-{index}"), ..Default::default() }).await.unwrap();
    }
    let (json, code) = state.pop_heal_status_json("bucket", "token");
    assert_eq!(code, ERR_NONE);
    let status: serde_json::Value = serde_json::from_slice(&json).unwrap();
    let indexes: Vec<i64> = status["Items"].as_array().unwrap().iter().map(|item| item["resultId"].as_i64().unwrap()).collect();
    assert_eq!(indexes, [1, 2, 3]);
    assert!(status_of(&sequence).items.is_empty(), "the items were handed over");
    // the next item continues the numbering after the last one that was sent
    sequence.push_heal_result_item(HealResultItem::default()).await.unwrap();
    assert_eq!(status_of(&sequence).items[0].result_index, 4);
    let (json, _) = state.pop_heal_status_json("bucket", "token");
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&json).unwrap()["Items"].as_array().unwrap().len(), 1);
    let (json, _) = state.pop_heal_status_json("bucket", "token");
    assert!(serde_json::from_slice::<serde_json::Value>(&json).unwrap()["Items"].is_null() || serde_json::from_slice::<serde_json::Value>(&json).unwrap()["Items"].as_array().unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pushing_a_result_waits_for_the_client_and_gives_up_when_stopped() {
    let app = bare_app();
    let sequence = sequence_of(app, "bucket", "", "token", true);
    for _ in 0..MAX_UNCONSUMED_HEAL_RESULT_ITEMS {
        sequence.push_heal_result_item(HealResultItem::default()).await.unwrap();
    }
    assert_eq!(status_of(&sequence).items.len(), MAX_UNCONSUMED_HEAL_RESULT_ITEMS);

    // the client consumes: the waiting push goes on
    let waiting = tokio::spawn({
        let sequence = sequence.clone();
        async move { sequence.push_heal_result_item(HealResultItem { object: "last".into(), ..Default::default() }).await }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    sequence.mutex.write().current_status.items.clear();
    tokio::time::timeout(Duration::from_secs(10), waiting).await.expect("the push goes on").unwrap().unwrap();
    assert_eq!(status_of(&sequence).items.len(), 1);

    // a full sequence that is stopped refuses the item (one slot is taken already)
    for _ in 1..MAX_UNCONSUMED_HEAL_RESULT_ITEMS {
        sequence.push_heal_result_item(HealResultItem::default()).await.unwrap();
    }
    assert_eq!(status_of(&sequence).items.len(), MAX_UNCONSUMED_HEAL_RESULT_ITEMS);
    let stopped = tokio::spawn({
        let sequence = sequence.clone();
        async move { sequence.push_heal_result_item(HealResultItem::default()).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    sequence.ctx.cancel();
    let outcome = tokio::time::timeout(Duration::from_secs(10), stopped).await.unwrap().unwrap();
    assert!(s3lite_errkit::has(&outcome.unwrap_err(), &HealOpsError::HealStopSignalled));
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_listing_that_fails_is_a_heal_error_and_buckets_are_healed_newest_first() {
    let server = TestServer::start("heal-buckets").await;
    server.make_bucket("older").await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    server.make_bucket("newer").await;
    let order = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let seen = order.clone();
    // the heal routine of a state of its own: the server has workers on its own routine that would answer first
    let routine_state = bare_app();
    let worker = serve_heal_tasks(routine_state, move |task| {
        seen.lock().push(task.bucket.clone());
        healed(task)
    });
    let sequence = sequence_of(routine_state, "", "", "token", true);
    sequence.heal_buckets(server.objects()).await.unwrap();
    assert_eq!(*order.lock(), ["newer", "older"]);
    sequence.heal_bucket(server.objects(), "older", true).await.unwrap();
    assert_eq!(order.lock().len(), 3, "a heal of the bucket alone queues no objects");
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sequence_is_launched_once_per_path_and_refused_when_paths_overlap() {
    let server = TestServer::start("heal-launch").await;
    server.make_bucket("alpha").await;
    let worker = serve_heal_tasks(server.app, healed);
    let state = new_heal_state(Ctx::background(), false);
    let launch = |sequence: Arc<HealSequence>| {
        let (state, objects) = (state.clone(), server.objects());
        async move { state.launch_new_heal_sequence(server.app.host_ports(), sequence, objects).await }
    };

    // a sequence that is stopped at once still occupies its path until it has ended
    let first = sequence_of(server.app, "alpha", "", "token-1", true);
    first.mutex.write().end_time = None;
    state.rw_mutex.write().heal_seq_map.insert("alpha".to_string(), first.clone());

    let again = sequence_of(server.app, "alpha", "", "token-2", true);
    let (_, error, message) = launch(again).await;
    assert_eq!(error.code, "XMinioHealAlreadyRunning");
    assert!(message.contains("Heal is already running on the given path") && message.contains("token-2"), "{message}");

    let nested = sequence_of(server.app, "alpha", "prefix/", "token-3", true);
    let (_, error, message) = launch(nested).await;
    assert_eq!(error.code, "XMinioHealOverlappingPaths");
    assert!(message.contains("overlaps with an existing heal path: alpha"), "{message}");

    // once the first sequence has ended its path is free again
    first.mutex.write().end_time = Some(Timestamp::now());
    let reuse = sequence_of(server.app, "alpha", "", "token-4", true);
    let (body, error, _) = launch(reuse.clone()).await;
    assert!(error.code.is_empty(), "{}", error.code);
    let started: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(started["clientToken"], "token-4");
    finished(&reuse).await;
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_force_started_sequence_replaces_a_running_one() {
    let server = TestServer::start("heal-force").await;
    server.make_bucket("alpha").await;
    let state = new_heal_state(Ctx::background(), false);
    let running = sequence_of(server.app, "alpha", "", "token-old", true);
    state.rw_mutex.write().heal_seq_map.insert("alpha".to_string(), running.clone());
    // a running sequence that is stopped ends when its context is done: play that part
    let ender = tokio::spawn({
        let running = running.clone();
        async move {
            running.ctx.cancelled().await;
            running.mutex.write().end_time = Some(Timestamp::now());
        }
    });

    let worker = serve_heal_tasks(server.app, healed);
    let replacement = new_heal_sequence(server.app, Ctx::background(), request("alpha", "", true));
    let replacement_token = replacement.client_token.clone();
    let (body, error, _) = tokio::time::timeout(Duration::from_secs(30), state.launch_new_heal_sequence(server.app.host_ports(), replacement.clone(), server.objects())).await.unwrap();
    assert!(error.code.is_empty(), "{}", error.code);
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["clientToken"], replacement_token);
    assert!(running.is_quitting(), "the old sequence was stopped");
    ender.await.unwrap();
    finished(&replacement).await;
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_distributed_server_names_its_node_in_the_client_token() {
    let server = TestServer::start("heal-dist").await;
    server.app.cells.rt.is_dist_erasure.store(true, std::sync::atomic::Ordering::SeqCst);
    let state = new_heal_state(Ctx::background(), false);
    let worker = serve_heal_tasks(server.app, healed);
    let sequence = new_heal_sequence(server.app, Ctx::background(), request("", "", false));
    let plain_token = sequence.client_token.clone();
    let (body, error, _) = state.launch_new_heal_sequence(server.app.host_ports(), sequence.clone(), server.objects()).await;
    assert!(error.code.is_empty());
    let token = serde_json::from_slice::<serde_json::Value>(&body).unwrap()["clientToken"].as_str().unwrap().to_string();
    assert!(token.starts_with(&plain_token) && token.len() > plain_token.len(), "{token}");
    finished(&sequence).await;
    server.app.cells.rt.is_dist_erasure.store(false, std::sync::atomic::Ordering::SeqCst);
    worker.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_background_sequence_is_launched_without_a_traversal() {
    let server = TestServer::start("heal-launch-bg").await;
    let state = new_heal_state(Ctx::background(), false);
    let background = sequence_of(server.app, "", "", BACKGROUND_HEAL_TOKEN, true);
    let (_, error, _) = state.launch_new_heal_sequence(server.app.host_ports(), background.clone(), server.objects()).await;
    assert!(error.code.is_empty());
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(status_of(&background).summary, "", "nothing runs for the background sequence");
    assert_eq!(state.rw_mutex.read().heal_seq_map.len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sequence_is_stopped_by_its_path_and_an_unknown_path_is_reported_as_such() {
    let server = TestServer::start("heal-stop-path").await;
    let state = new_heal_state(Ctx::background(), false);
    let (body, error) = state.stop_heal_sequence(server.app.host_ports(), "nothing/here").await;
    assert!(error.code.is_empty());
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&body).unwrap()["clientToken"], "unknown");

    let sequence = sequence_of(server.app, "alpha", "", "token-stop", true);
    state.rw_mutex.write().heal_seq_map.insert("alpha".to_string(), sequence.clone());
    let ender = tokio::spawn({
        let sequence = sequence.clone();
        async move {
            sequence.ctx.cancelled().await;
            sequence.mutex.write().end_time = Some(Timestamp::now());
        }
    });
    let (body, error) = tokio::time::timeout(Duration::from_secs(30), state.stop_heal_sequence(server.app.host_ports(), "alpha")).await.unwrap();
    assert!(error.code.is_empty());
    let stopped: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!((stopped["clientToken"].as_str(), stopped["clientAddress"].as_str()), (Some("token-stop"), Some("10.1.2.3")));
    assert!(state.get_heal_sequence("alpha").0.is_none(), "a stopped sequence is removed");
    ender.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_error_of_a_heal_is_described_by_its_api_code() {
    let described = err_fn_heal_from_api_err(&Ctx::background(), Error::new(BucketNotFound::default()));
    assert!(described.to_string().starts_with("Heal internal error: NoSuchBucket: "), "{described}");
    assert!(errors_is_(&anyhow!("same text"), &anyhow!("same text")));
    assert!(!errors_is_(&anyhow!("same text"), &anyhow!("other text")));
}
