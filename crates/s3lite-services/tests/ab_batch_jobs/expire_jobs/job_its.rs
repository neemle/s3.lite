use crate::common::*;
use crate::prelude::*;
use crate::start_authorized::{expire_job, info_of};
use s3lite_ctx::Ctx;
use s3lite_testkit::services_server::TestServer;
use std::time::Duration;
use crate::expire_jobs::rule_job::{exists, expire_of, job_of, rule, run, run_as_root};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_resumes_after_the_key_its_report_names() {
    let server = TestServer::start("expire-resume").await;
    server.make_bucket("bucket").await;
    for key in ["a", "b", "c", "d"] {
        server.put_object("bucket", key, b"data").await;
    }
    let job = job_of("job-resume", expire_of("bucket", vec![rule("object", "")]), submitter_of(&server, &root_credentials()));
    let mut earlier = info_of(&job);
    earlier.object = "b".into();
    earlier.bucket = "bucket".into();
    earlier.update_after(&Ctx::background(), &*server.objects(), Duration::ZERO, &job).await.unwrap();
    let (outcome, report) = run(&server, &job).await;
    outcome.unwrap();
    assert!(report.complete);
    assert!(exists(&server, "bucket", "a").await && exists(&server, "bucket", "b").await, "done by the earlier run");
    assert!(!exists(&server, "bucket", "c").await && !exists(&server, "bucket", "d").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_is_complete_is_not_run_again() {
    let server = TestServer::start("expire-complete").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a", b"data").await;
    let job = job_of("job-complete", expire_of("bucket", vec![rule("object", "")]), submitter_of(&server, &root_credentials()));
    let mut done = info_of(&job);
    done.complete = true;
    done.update_after(&Ctx::background(), &*server.objects(), Duration::ZERO, &job).await.unwrap();
    let (outcome, _) = run(&server, &job).await;
    outcome.unwrap();
    assert!(exists(&server, "bucket", "a").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_outcome_of_a_job_is_sent_to_its_notification_endpoint() {
    let server = TestServer::start("expire-notified").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.log", b"log").await;
    let transport = RecordingTransport::answering(200);
    install_transport(&server, transport.clone());
    let expire = BatchJobExpire { notification_cfg: BatchJobNotification { endpoint: "http://notify.example/done".into(), ..Default::default() }, ..expire_of("bucket", vec![rule("object", "*.log")]) };
    let (outcome, _) = run_as_root(&server, "job-notified", expire.clone()).await;
    outcome.unwrap();
    let seen = transport.seen.lock().clone();
    assert_eq!(seen.len(), 1);
    let body: serde_json::Value = serde_json::from_slice(&seen[0].2).unwrap();
    assert_eq!(body["jobID"], "job-notified");

    // an endpoint that refuses the notification does not fail the job
    server.put_object("bucket", "b.log", b"log").await;
    install_transport(&server, RecordingTransport::answering(500));
    let (outcome, _) = run_as_root(&server, "job-notified-again", expire).await;
    outcome.unwrap();
}

/// The object of the pooled job is gone and the pool no longer lists the job as running.
async fn job_pooled_has_expired(server: &TestServer, pool: &BatchJobPool) -> bool {
    let state = pool.jmu.lock().job_owners.get("job-pooled").map(|owner| owner.state.clone()).unwrap_or_default();
    !exists(server, "bucket", "a.log").await && state != "running"
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_job_pool_runs_a_queued_expire_job_to_its_end() {
    let server = TestServer::start("expire-pool").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.log", b"log").await;
    let pool = new_batch_job_pool(Ctx::background().child(), server.objects(), 2, server.app);
    let job = job_of("job-pooled", expire_of("bucket", vec![rule("object", "*.log")]), submitter_of(&server, &root_credentials()));
    let mut request = BatchJobRequest { id: "job-pooled".into(), expire: job.expire.clone(), submitter: job.submitter.clone(), started: job.started, ..Default::default() };
    request.save(server.app, &Ctx::background(), &*server.objects()).await.unwrap();
    pool.queue_job(request).unwrap();
    let finished = tokio::time::timeout(Duration::from_secs(60), async {
        while !job_pooled_has_expired(&server, &pool).await {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(finished.is_ok(), "the worker of the pool expired the object");
    pool.ctx.cancel();
}
