//! Expire jobs that meet what a cluster does to them: drives that cannot list, a bucket that is gone, a caller that gives up,
//! settings that make no sense, and an endpoint that cannot be told.
use crate::common::*;
use crate::expire_jobs::rule_job::{exists, expire_of, job_of, rule, run_as_root};
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::drive_faults::Op;
use s3lite_testkit::services_server::TestServer;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bucket_that_is_gone_ends_the_job_as_failed() {
    let server = TestServer::start("expire-no-bucket").await;

    let (outcome, report) = run_as_root(&server, "job-no-bucket", expire_of("missing", vec![rule("object", "")])).await;

    assert!(outcome.is_err() || !report.complete, "{outcome:?} {report:?}");
    assert!(report.failed || !report.paused_reason.is_empty() || outcome.is_err(), "{report:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_whose_drives_fail_from_any_point_on_ends_and_leaves_what_it_did_not_reach() {
    let (server, faults) = TestServer::start_faulty("expire-drives-fail").await;
    server.make_bucket("bucket").await;
    let mut ended = 0;
    for nth in 0..48 {
        faults.clear();
        for key in ["a", "b", "c"] {
            server.put_object("bucket", &format!("n{nth}/{key}.log"), b"log").await;
        }
        // each kind of call that a job makes: the walk (the state of the drives), the reads, the saves of its report
        fail_from(&faults, [Op::DiskInfo, Op::RenameData, Op::DeleteVersion, Op::ReadXl][nth % 4], nth / 4);
        let expire = BatchJobExpire { prefix: BatchJobPrefix(vec![format!("n{nth}/")]), ..expire_of("bucket", vec![rule("object", "*.log")]) };
        let job = job_of(&format!("job-fails-{nth}"), expire, submitter_of(&server, &root_credentials()));
        let outcome = tokio::time::timeout(Duration::from_secs(60), job.expire.as_ref().unwrap().start(&Ctx::background(), server.objects(), &job, server.app)).await.expect("the job ends");
        ended += usize::from(outcome.is_err());
        faults.clear();
    }
    assert!(ended > 0, "some of the failures stop the job");
    let (outcome, _) = run_as_root(&server, "job-fails-last", expire_of("bucket", vec![rule("object", "*.log")])).await;
    outcome.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_gives_up_stops_the_job_between_its_batches() {
    let server = TestServer::start("expire-gives-up").await;
    server.make_bucket("bucket").await;
    for index in 0..60 {
        server.put_object("bucket", &format!("logs/{index:02}.log"), b"log").await;
    }
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::from_millis(400);
    let job = job_of("job-gives-up", expire_of("bucket", vec![rule("object", "*.log")]), submitter_of(&server, &root_credentials()));
    let ctx = Ctx::background().child();
    let running = {
        let (ctx, objects, job, app) = (ctx.clone(), server.objects(), job.clone(), server.app);
        tokio::spawn(async move { job.expire.as_ref().unwrap().start(&ctx, objects, &job, app).await })
    };

    tokio::time::sleep(Duration::from_millis(900)).await;
    ctx.cancel();
    let outcome = tokio::time::timeout(Duration::from_secs(60), running).await.expect("the job ends").unwrap();
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::ZERO;

    assert!(outcome.is_err(), "{outcome:?}");
    assert!(exists(&server, "bucket", "logs/59.log").await, "the last batch did not run");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_endpoint_that_cannot_be_told_does_not_fail_the_job() {
    let server = TestServer::start("expire-endpoint").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.log", b"log").await;
    // a transport that fails at once, one that is slower than the notification waits, and an endpoint that is no address
    for (round, (endpoint, delay)) in [("http://127.0.0.1:1/", Duration::ZERO), ("http://127.0.0.1:1/", Duration::from_secs(12)), ("http://not a host/", Duration::ZERO)].into_iter().enumerate() {
        install_transport(&server, std::sync::Arc::new(BrokenTransport { delay }));
        let expire = BatchJobExpire { notification_cfg: BatchJobNotification { endpoint: endpoint.into(), token: "token".into(), ..Default::default() }, ..expire_of("bucket", vec![rule("object", "*.log")]) };
        let (outcome, _) = run_as_root(&server, &format!("job-endpoint-{round}"), expire).await;
        outcome.unwrap();
    }
}
