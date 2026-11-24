//! Key rotation over what a cluster does to it: a listing that says the bucket is gone, a bucket that cannot be looked at, a
//! version that vanished before it was read, an object of the KMS, a report that cannot be saved while the job goes on.
use super::kms_rotation::{install_kms, job_of, put_encrypted, rotation, run};
use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_services::internal::crypto;
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_testkit::services_server::TestServer;
use std::collections::HashMap;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_says_the_bucket_is_gone_fails_the_rotation_with_that_error() {
    let server = TestServer::start("tail-rotate-gone").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let faulty = FaultyObjects::install(server.app);
    faulty.fail_with("walk", || BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into());
    let job = job_of("tail-rotate-gone", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let error = job.key_rotate.as_ref().unwrap().start(&Ctx::background(), faulty.clone(), job.clone(), server.app).await.failure();
    assert!(is_err_bucket_not_found(&error), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_cannot_be_looked_at_cannot_be_rotated() {
    let server = TestServer::start("tail-rotate-lookup").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    let faulty = FaultyObjects::install(server.app);
    faulty.fail("get_bucket_info");
    let error = rotation("bucket", SSES3, "").ensure_valid(server.app.host_ports(), &Ctx::background(), &BatchJobRequest::default(), &*faulty).await.failure();
    assert!(!is_err_bucket_not_found(&error), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_that_vanished_before_it_was_read_cannot_be_rotated() {
    let server = TestServer::start("tail-rotate-vanished").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    let submitter = submitter_of(&server, &root_credentials());
    let ghost = ObjectInfo { name: "ghost".into(), bucket: "bucket".into(), user_defined: HashMap::from([(crypto::META_SEALED_KEY_S3.to_string(), "sealed".to_string())]), ..Default::default() };
    let actor = BatchActor { app: server.app, sub: &submitter };
    assert!(rotation("bucket", SSES3, "").key_rotate(&Ctx::background(), &*server.objects(), ghost, actor).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_rotates_the_objects_of_the_kms_to_another_key() {
    let server = TestServer::start("tail-rotate-kms").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-kms").await;
    let job = job_of("tail-rotate-kms", rotation("bucket", SSEKMS, "key-1"), submitter_of(&server, &root_credentials()));
    let (outcome, report) = run(&server, job).await;
    outcome.unwrap();
    assert!(report.complete && report.objects == 1, "{report:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_goes_on_when_its_progress_cannot_be_saved() {
    let server = TestServer::start("tail-rotate-unsaved").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    for index in 0..3 {
        put_encrypted(&server, "bucket", &format!("secret-{index}"), "sse-s3").await;
    }
    let faulty = FaultyObjects::install(server.app);
    // the storage stops taking the reports when the first object is copied, which takes longer than a report may be kept back
    let breaking = faulty.clone();
    faulty.on_call("copy_object", move || {
        breaking.fail("put_object");
        std::thread::sleep(Duration::from_secs(11));
    });
    let job = job_of("tail-rotate-unsaved", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let outcome = job.key_rotate.as_ref().unwrap().start(&Ctx::background(), faulty.clone(), job.clone(), server.app).await;
    outcome.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_goes_through_a_cluster_without_a_pool_layer() {
    let server = TestServer::start("tail-rotate-no-pools").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let pools = server.app.infra.pools.as_ref();
    server.app.infra.pools.svc_set(None);
    let job = job_of("tail-rotate-no-pools", rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
    let (outcome, report) = run(&server, job).await;
    server.app.infra.pools.svc_set(pools);
    outcome.unwrap();
    assert!(report.complete && report.objects == 1, "{report:?}");
}
