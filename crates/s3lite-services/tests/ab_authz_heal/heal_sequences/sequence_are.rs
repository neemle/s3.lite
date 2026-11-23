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

pub(super) fn bare_app() -> &'static AppState {
    Box::leak(Box::new(AppState::new()))
}

/// A heal sequence over the state, built by hand so that every field of it is chosen.
pub(super) fn sequence_of(app: &'static AppState, bucket: &str, object: &str, token: &str, report_progress: bool) -> Arc<HealSequence> {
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

pub(super) fn request<'a>(bucket: &'a str, prefix: &'a str, force_start: bool) -> HealSequenceRequest<'a> {
    HealSequenceRequest { bucket, obj_prefix: prefix, client_addr: "10.1.2.3", heal_options: HealOpts { recursive: true, ..Default::default() }, force_start }
}

/// The background heal routine of the state, played by the test: every task is answered with `answer`.
pub(super) fn serve_heal_tasks(app: &'static AppState, answer: impl Fn(&HealTask) -> HealResult + Send + 'static) -> JoinHandle<()> {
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

pub(super) fn healed(task: &HealTask) -> HealResult {
    HealResult { result: HealResultItem { bucket: task.bucket.clone(), object: task.object.clone(), ..Default::default() }, err: None }
}

pub(super) fn status_of(sequence: &HealSequence) -> HealSequenceStatus {
    sequence.mutex.read().current_status.clone()
}

pub(super) async fn finished(sequence: &Arc<HealSequence>) {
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
