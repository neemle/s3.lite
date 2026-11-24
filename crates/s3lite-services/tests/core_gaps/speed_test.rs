//! The downloads of a speed test over a server that has no more of the objects, or fails.
use s3lite_ctx::Ctx;
use s3lite_s3client as s3c;
use s3lite_s3client::pkg::credentials;
use s3lite_services::cmd::*;
use s3lite_services::internal::auth;
use s3lite_testkit::http_server::{HttpServer, Resp};
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

fn core_of(server: &HttpServer) -> s3c::Core {
    let host = server.base().trim_start_matches("http://").to_string();
    let options = s3c::Options::<()> { creds: credentials::new_static_v4("access", "secret-key-1234", ""), secure: false, region: "us-east-1".to_string(), max_retries: s3c::NO_RETRIES, ..Default::default() };
    let _unit: () = options.transport;
    s3c::Core { client: s3c::new(&host, &options).expect("a client") }
}

fn run_of() -> Arc<SpeedTestRun> {
    let opts = SpeedTestOpts { object_size: 4, concurrency_start: 1, concurrency: 1, duration: Duration::from_secs(1), autotune: false, storage_class: String::new(), bucket_name: "speed".to_string(), enable_sha256: false, enable_multipart: false, creds: auth::Credentials::default() };
    Arc::new(SpeedTestRun::new(opts))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_download_that_the_server_has_no_more_is_skipped_and_one_that_fails_is_the_failure_of_the_test() {
    let status = Arc::new(AtomicU16::new(404));
    let server = {
        let status = status.clone();
        HttpServer::start(move |_, _| match status.load(Ordering::SeqCst) {
            200 => Resp::text(200, "data"),
            code => Resp::empty(code),
        })
    };
    let (core, options, run) = (core_of(&server), s3c::GetObjectOptions::default(), run_of());
    let ctx = Ctx::background();

    // no object: the next one is tried; an object: it is read to its end; a failure: it is the failure of the test
    assert!(run.open_download(&ctx, &core, &options, "gone").await.expect("an absence is no failure").is_none());
    status.store(200, Ordering::SeqCst);
    let object = run.open_download(&ctx, &core, &options, "there").await.expect("the object").expect("an object");
    run.drain_download(object, std::time::Instant::now()).expect("the object is read");
    status.store(500, Ordering::SeqCst);
    assert!(run.open_download(&ctx, &core, &options, "broken").await.is_err());

    // a worker that has no uploads has nothing to download
    run.download_worker(&ctx, &core, options.clone(), 0).await;
    assert!(run.failure.lock().is_empty());

    // the objects of a worker that are all gone: it goes on until the phase ends
    run.objects_per_worker[0].store(1, Ordering::SeqCst);
    status.store(404, Ordering::SeqCst);
    let phase = Ctx::background().with_timeout(Duration::from_millis(300));
    run.download_worker(&phase, &core, options.clone(), 0).await;
    assert!(run.failure.lock().is_empty(), "objects that are gone are no failure");

    // a server that fails ends the worker with the failure
    status.store(500, Ordering::SeqCst);
    let phase = Ctx::background().with_timeout(Duration::from_secs(5));
    run.download_worker(&phase, &core, options, 0).await;
    assert!(!run.failure.lock().is_empty(), "the failure of the server is the failure of the test");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_retention_of_an_object_is_asked_of_the_target_by_its_client() {
    let server = HttpServer::start(|_, _| Resp::empty(404));
    let target = TargetClient {
        client: core_of(&server).client,
        health_check_duration: Duration::from_secs(1),
        bucket: "target".to_string(),
        replicate_sync: false,
        storage_class: String::new(),
        disable_proxy: false,
        arn: "arn:aws:iam::123:role/target".to_string(),
        reset_id: String::new(),
        endpoint: server.base(),
        secure: false,
    };

    let asked = ObjectRetentionGetter::get_object_retention(&target, &Ctx::background(), "target", "object", "").await;

    assert!(asked.is_err(), "the target has no such object");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_speed_test_of_a_node_that_has_no_object_layer_is_refused() {
    let state: &'static AppState = Box::leak(Box::new(AppState::new()));
    let opts = SpeedTestOpts { object_size: 4, concurrency_start: 1, concurrency: 1, duration: Duration::from_secs(1), autotune: false, storage_class: String::new(), bucket_name: "speed".to_string(), enable_sha256: false, enable_multipart: false, creds: auth::Credentials::default() };

    let refused = self_speed_test(state, &Ctx::background(), opts).await.unwrap_err();

    assert!(s3lite_errkit::has(&refused, &s3lite_types::domain::types::PeerError::ServerNotInitialized));
}
