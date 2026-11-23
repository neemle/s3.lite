use crate::common::*;
use crate::prelude::*;
use s3lite_services::internal::crypto::Type as _;
use crate::start_authorized::info_of;
use s3lite_ctx::Ctx;
use s3lite_services::internal::{crypto, kms};
use s3lite_services::pkg::policy;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use crate::rotate_jobs::kms_rotation::{install_kms, job_of, put_encrypted, rotation, run, sealed_metadata, stored_metadata};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_rotates_the_encrypted_objects_it_selects_and_skips_the_rest() {
    let server = TestServer::start("rotate-job").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    for index in 0..3 {
        put_encrypted(&server, "bucket", &format!("secret-{index}"), "sse-s3").await;
    }
    server.put_object("bucket", "plain", b"plain").await;
    let before = stored_metadata(&server, "bucket", "secret-0").await;
    server.app.batch.batch_config.write().key_rotation_workers_wait = Duration::from_millis(1);
    let job = job_of("job-rotate", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    server.app.batch.batch_config.write().key_rotation_workers_wait = Duration::ZERO;
    assert!(report.complete && !report.failed, "{}", report.failure_reason);
    assert_eq!(report.objects, 3);
    assert_ne!(before.get(crypto::META_SEALED_KEY_S3), stored_metadata(&server, "bucket", "secret-0").await.get(crypto::META_SEALED_KEY_S3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_resumes_after_the_cursor_of_its_report() {
    let server = TestServer::start("rotate-resume").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    for key in ["a", "b", "c"] {
        put_encrypted(&server, "bucket", key, "sse-s3").await;
    }
    let before_a = stored_metadata(&server, "bucket", "a").await;
    let before_c = stored_metadata(&server, "bucket", "c").await;
    let job = job_of("job-rotate-resume", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let mut earlier = info_of(&job);
    earlier.object = "b".into();
    earlier.update_after(&Ctx::background(), &*server.objects(), Duration::ZERO, &job).await.unwrap();
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.complete);
    assert_eq!(before_a.get(crypto::META_SEALED_KEY_S3), stored_metadata(&server, "bucket", "a").await.get(crypto::META_SEALED_KEY_S3), "done by the earlier run");
    assert_ne!(before_c.get(crypto::META_SEALED_KEY_S3), stored_metadata(&server, "bucket", "c").await.get(crypto::META_SEALED_KEY_S3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_the_job_cannot_rotate_makes_the_job_fail_after_its_attempts() {
    let server = TestServer::start("rotate-failing").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let job = job_of("job-rotate-failing", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    // the key service goes away while the job is queued
    server.app.cells.cfg.kms.svc_set(None);
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.failed && !report.complete, "{report:?}");
    assert_eq!(report.objects_failed, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_locked_object_is_counted_as_skipped_and_the_job_completes() {
    let server = TestServer::start("rotate-job-locked").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    let mut metadata = sealed_metadata(&server, "bucket", "held", "sse-s3").await;
    metadata.insert("x-amz-object-lock-legal-hold".into(), "ON".into());
    server.put_object_with("bucket", "held", b"data", ObjectOptions { user_defined: metadata, ..Default::default() }).await;
    let job = job_of("job-rotate-locked", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.complete);
    assert_eq!(report.versions_skipped_locked, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_of_a_submitter_without_permission_is_refused_and_one_over_a_missing_bucket_fails() {
    let server = TestServer::start("rotate-job-refused").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let nobody = server.add_user("nobody", "nobody-secret-key", None).await;
    let job = job_of("job-rotate-nobody", rotation("bucket", SSES3, ""), submitter_of(&server, &nobody));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.failed && report.failure_reason.contains("is not allowed"));

    let job = job_of("job-rotate-missing", rotation("missing", SSES3, ""), submitter_of(&server, &root_credentials()));
    let ctx = Ctx::background();
    let outcome = job.key_rotate.as_ref().unwrap().start(&ctx, server.objects(), job.clone(), server.app).await;
    assert!(outcome.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_of_a_cancelled_context_stops_with_its_cause() {
    let server = TestServer::start("rotate-job-cancelled").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let job = job_of("job-rotate-cancelled", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let ctx = Ctx::background().child();
    ctx.cancel_with_cause(Some(anyhow!("the pool is shutting down")));
    let outcome = job.key_rotate.as_ref().unwrap().start(&ctx, server.objects(), job.clone(), server.app).await;
    assert!(outcome.is_err(), "a job of a context that ended does not complete");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_outcome_of_a_rotation_job_is_sent_to_its_endpoint() {
    let server = TestServer::start("rotate-notified").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let transport = RecordingTransport::answering(200);
    install_transport(&server, transport.clone());
    let mut definition = rotation("bucket", SSES3, "");
    definition.flags.notify = BatchJobNotification { endpoint: "http://notify.example/rotated".into(), token: "Bearer t".into(), ..Default::default() };
    let (outcome, _) = run(&server, job_of("job-rotate-notified", definition.clone(), submitter_of(&server, &root_credentials()))).await;
    outcome.unwrap();
    assert_eq!(transport.seen.lock().len(), 1);

    install_transport(&server, RecordingTransport::answering(500));
    let (outcome, _) = run(&server, job_of("job-rotate-notified-again", definition, submitter_of(&server, &root_credentials()))).await;
    outcome.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_over_several_pools_rewrites_the_copy_in_the_pool_that_holds_it() {
    let server = TestServer::start_pools("rotate-pools", 2).await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let before = stored_metadata(&server, "bucket", "secret").await;
    let job = job_of("job-rotate-pools", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.complete && report.objects == 1, "{report:?}");
    assert_ne!(before.get(crypto::META_SEALED_KEY_S3), stored_metadata(&server, "bucket", "secret").await.get(crypto::META_SEALED_KEY_S3));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_version_of_an_object_is_read_from_the_pool_that_holds_it() {
    let server = TestServer::start_pools("rotate-read", 2).await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "k", b"data").await;
    let ctx = Ctx::background();
    let (info, pool) = batch_rotate_read(server.app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), &ctx, &*server.objects(), "bucket", "k", ObjectOptions::default()).await.unwrap();
    assert_eq!(info.name, "k");
    assert!(pool >= 0);
    assert!(batch_rotate_read(server.app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), &ctx, &*server.objects(), "bucket", "missing", ObjectOptions::default()).await.is_err());

    let single = TestServer::start("rotate-read-single").await;
    single.make_bucket("bucket").await;
    single.put_object("bucket", "k", b"data").await;
    let (_, pool) = batch_rotate_read(single.app.infra.pools.clone().as_deref().map(|pools| pools as &dyn BatchRotatePools), &ctx, &*single.objects(), "bucket", "k", ObjectOptions::default()).await.unwrap();
    assert_eq!(pool, -1);
}
