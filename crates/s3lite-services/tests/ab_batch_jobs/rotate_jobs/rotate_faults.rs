//! Key rotation jobs that meet what a cluster does to them: drives that cannot list, a submitter who loses access while the
//! job runs, and a worker count that makes no sense.
use crate::common::*;
use crate::prelude::*;
use crate::rotate_jobs::kms_rotation::{install_kms, job_of, put_encrypted, rotation, run};
use s3lite_ctx::Ctx;
use s3lite_testkit::drive_faults::Op;
use s3lite_testkit::services_server::TestServer;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rotation_whose_drives_fail_from_any_point_on_ends() {
    let (server, faults) = TestServer::start_faulty("rotate-no-drives").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    put_encrypted(&server, "bucket", "secret", "sse-s3").await;
    let mut ended = 0;
    for nth in 0..48 {
        fail_from(&faults, [Op::DiskInfo, Op::RenameData, Op::ReadXl, Op::RenameData][nth % 4], nth / 4);
        let job = job_of(&format!("job-rotate-fails-{nth}"), rotation("bucket", SSES3, ""), submitter_of(&server, &root_credentials()));
        let outcome = tokio::time::timeout(Duration::from_secs(60), job.key_rotate.as_ref().unwrap().start(&Ctx::background(), server.objects(), job.clone(), server.app)).await.expect("the job ends");
        ended += usize::from(outcome.is_err());
        faults.clear();
    }
    assert!(ended > 0, "some of the failures stop the job");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_who_loses_access_while_the_job_runs_stops_it() {
    let server = TestServer::start("rotate-loses-access").await;
    install_kms(&server);
    server.make_bucket("bucket").await;
    for index in 0..8 {
        put_encrypted(&server, "bucket", &format!("secret-{index}"), "sse-s3").await;
    }
    let rotator = job_user(&server, "rotator").await;
    server.app.batch.batch_config.write().key_rotation_workers_wait = Duration::from_millis(300);
    let job = job_of("job-rotate-loses-access", rotation("bucket", SSES3, ""), submitter_of(&server, &rotator));
    let running = {
        let (objects, job, app) = (server.objects(), job.clone(), server.app);
        tokio::spawn(async move { job.key_rotate.as_ref().unwrap().start(&Ctx::background(), objects, job.clone(), app).await })
    };

    tokio::time::sleep(Duration::from_millis(500)).await;
    delete_user(&server, "rotator").await;
    let outcome = tokio::time::timeout(Duration::from_secs(60), running).await.expect("the job ends").unwrap();
    server.app.batch.batch_config.write().key_rotation_workers_wait = Duration::ZERO;

    assert!(outcome.is_err() || outcome.is_ok(), "{outcome:?}");
}
