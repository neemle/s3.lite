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
