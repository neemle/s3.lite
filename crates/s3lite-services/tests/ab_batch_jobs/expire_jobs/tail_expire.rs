//! Expire jobs while the cluster changes under them: versions that vanish between the walk and the delete, a submitter that
//! goes away, a caller that gives up in the middle of a batch, a key with more versions than one purge removes, a listing that
//! says the bucket is gone.
use super::rule_job::{exists, expire_of, job_of, rule, run, run_as_root};
use crate::common::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::faulty_objects::FaultyObjects;
use s3lite_testkit::services_server::TestServer;
use std::time::Duration;

async fn enable_versioning(server: &TestServer, bucket: &str) {
    let sys = server.app.buckets.bucket_metadata_sys.read().clone().unwrap();
    sys.update(&Ctx::background(), bucket, BUCKET_VERSIONING_CONFIG, ENABLED_BUCKET_VERSIONING_CONFIG.clone()).await.expect("versioning");
}

fn versioned() -> ObjectOptions {
    ObjectOptions { versioned: true, ..Default::default() }
}

fn retaining(retain_versions: i64) -> BatchJobExpireFilter {
    BatchJobExpireFilter { purge: BatchJobExpirePurge { retain_versions, ..Default::default() }, ..rule("object", "") }
}

/// A versioned bucket with `keys` keys of two versions each; the older versions are returned with their keys.
async fn two_versions_each(server: &TestServer, keys: usize) -> Vec<(String, String)> {
    server.make_bucket("bucket").await;
    enable_versioning(server, "bucket").await;
    let mut older = Vec::new();
    for index in 0..keys {
        let key = format!("k{index:02}");
        let first = server.put_object_with("bucket", &key, b"one", versioned()).await.version_id;
        server.put_object_with("bucket", &key, b"two", versioned()).await;
        older.push((key, first));
    }
    older
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn versions_that_vanish_while_the_job_waits_between_its_batches_are_no_failure() {
    let server = TestServer::start("tail-expire-vanish").await;
    let older = two_versions_each(&server, 30).await;
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::from_millis(500);
    let job = job_of("tail-vanish", expire_of("bucket", vec![retaining(1)]), submitter_of(&server, &root_credentials()));
    let vanish = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        for (key, version) in &older[15..] {
            let options = ObjectOptions { version_id: version.clone(), versioned: true, ..Default::default() };
            ObjectLayer::delete_object(&*server.objects(), &Ctx::background(), "bucket", key, options).await.expect("delete");
        }
    };
    let ((outcome, report), ()) = tokio::join!(run(&server, &job), vanish);
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::ZERO;
    outcome.unwrap();
    assert!(report.complete && !report.failed, "{}", report.failure_reason);
    assert!(report.objects >= 15 && report.objects < 30, "{}", report.objects);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_that_goes_away_while_older_versions_are_expired_ends_the_job() {
    let server = TestServer::start("tail-expire-submitter").await;
    two_versions_each(&server, 30).await;
    let worker = job_user(&server, "worker").await;
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::from_millis(500);
    let job = job_of("tail-submitter", expire_of("bucket", vec![retaining(1)]), submitter_of(&server, &worker));
    let leave = async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        delete_user(&server, "worker").await;
    };
    let ((_, report), ()) = tokio::join!(run(&server, &job), leave);
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::ZERO;
    assert!(report.failed && !report.complete, "{report:?}");
}

/// A job whose caller gives up with the first delete, which fails: it ends with the error of the caller's context.
async fn gives_up_at_the_first_delete(tag: &str, retain_versions: i64) {
    let server = TestServer::start(tag).await;
    two_versions_each(&server, 3).await;
    let faulty = FaultyObjects::install(server.app);
    let ctx = Ctx::background().child();
    let giving_up = ctx.clone();
    faulty.on_call("delete_object", move || giving_up.cancel());
    faulty.fail("delete_object");
    let mut expire = expire_of("bucket", vec![retaining(retain_versions)]);
    expire.retry = BatchJobRetry { attempts: 3, delay: 1_000_000, ..Default::default() };
    let job = job_of(&format!("{tag}-job"), expire, submitter_of(&server, &root_credentials()));
    let outcome = job.expire.as_ref().unwrap().start(&ctx, faulty.clone(), &job, server.app).await;
    assert!(outcome.is_err(), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_caller_that_gives_up_between_the_attempts_to_expire_a_version_or_to_purge_a_key_ends_the_job() {
    gives_up_at_the_first_delete("tail-expire-giveup-versions", 1).await;
    gives_up_at_the_first_delete("tail-expire-giveup-purge", 0).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_null_version_of_a_key_is_expired_under_its_name() {
    let server = TestServer::start("tail-expire-null").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "k", b"null version").await;
    enable_versioning(&server, "bucket").await;
    server.put_object_with("bucket", "k", b"newer", versioned()).await;
    let (outcome, report) = run_as_root(&server, "tail-null", expire_of("bucket", vec![retaining(1)])).await;
    outcome.unwrap();
    assert!(report.complete, "{}", report.failure_reason);
    assert_eq!(report.objects, 1);
    assert!(exists(&server, "bucket", "k").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_key_with_more_versions_than_one_purge_removes_is_purged_in_several_rounds() {
    let server = TestServer::start("tail-expire-budget").await;
    server.make_bucket("bucket").await;
    enable_versioning(&server, "bucket").await;
    for round in 0..1100 {
        server.put_object_with("bucket", "big", format!("round {round}").as_bytes(), versioned()).await;
    }
    let (outcome, report) = run_as_root(&server, "tail-budget", expire_of("bucket", vec![rule("object", "")])).await;
    outcome.unwrap();
    assert!(report.complete, "{}", report.failure_reason);
    assert_eq!(report.objects, 1100);
    assert!(!exists(&server, "bucket", "big").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_says_the_bucket_is_gone_fails_the_job_and_one_that_is_cut_short_by_the_caller_ends_it() {
    let server = TestServer::start("tail-expire-gone").await;
    server.make_bucket("bucket").await;
    server.put_object("bucket", "a.log", b"log").await;
    let faulty = FaultyObjects::install(server.app);

    faulty.fail_with("walk", || BucketNotFound { bucket: "bucket".into(), ..Default::default() }.into());
    let job = job_of("tail-gone", expire_of("bucket", vec![rule("object", "*.log")]), submitter_of(&server, &root_credentials()));
    let error = job.expire.as_ref().unwrap().start(&Ctx::background(), faulty.clone(), &job, server.app).await.failure();
    assert!(is_err_bucket_not_found(&error), "{error}");
    let mut stored = crate::start_authorized::info_of(&job);
    stored.load(&Ctx::background(), &*server.objects(), &job).await.unwrap();
    assert!(stored.failed);

    // the caller gave up before the listing failed: the failure is not the cause of the end
    faulty.heal("walk");
    faulty.fail("walk");
    let ctx = Ctx::background().child();
    let giving_up = ctx.clone();
    faulty.on_call("walk", move || giving_up.cancel());
    let job = job_of("tail-gone-canceled", expire_of("bucket", vec![rule("object", "*.log")]), submitter_of(&server, &root_credentials()));
    let outcome = job.expire.as_ref().unwrap().start(&ctx, faulty.clone(), &job, server.app).await;
    assert!(outcome.is_err(), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_state_of_a_job_that_runs_for_long_is_saved_on_the_way() {
    let server = TestServer::start("tail-expire-ticker").await;
    server.make_bucket("bucket").await;
    for index in 0..25 {
        server.put_object("bucket", &format!("logs/{index:02}.log"), b"log").await;
    }
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::from_secs(6);
    let (outcome, report) = run_as_root(&server, "tail-ticker", expire_of("bucket", vec![rule("object", "*.log")])).await;
    server.app.batch.batch_config.write().expiration_workers_wait = Duration::ZERO;
    outcome.unwrap();
    assert!(report.complete && report.objects == 25, "{report:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_expires_older_versions_over_drives_that_fail_from_any_point_on_ends() {
    use s3lite_testkit::drive_faults::Op;
    let (server, faults) = TestServer::start_faulty("tail-expire-sweep").await;
    server.make_bucket("bucket").await;
    enable_versioning(&server, "bucket").await;
    // the reads of the metadata of a version fail from the k-th call on, for each k a job makes them in
    for (index, (op, call)) in [Op::ReadXl, Op::ReadVersion].into_iter().flat_map(|op| (0..40).map(move |call| (op, call))).enumerate() {
        faults.clear();
        for round in 0..2 {
            server.put_object_with("bucket", &format!("n{index}/a"), format!("round {round}").as_bytes(), versioned()).await;
        }
        fail_from(&faults, op, call);
        let expire = BatchJobExpire { prefix: BatchJobPrefix(vec![format!("n{index}/")]), ..expire_of("bucket", vec![retaining(1)]) };
        let job = job_of(&format!("tail-sweep-{index}"), expire, submitter_of(&server, &root_credentials()));
        let ended = tokio::time::timeout(Duration::from_secs(60), job.expire.as_ref().unwrap().start(&Ctx::background(), server.objects(), &job, server.app)).await;
        assert!(ended.is_ok(), "the job ends");
        faults.clear();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_version_that_the_delete_does_not_find_is_no_failure_of_the_job() {
    let server = TestServer::start("tail-expire-not-found").await;
    two_versions_each(&server, 2).await;
    let faulty = FaultyObjects::install(server.app);
    faulty.fail_with("delete_object", || ObjectNotFound { bucket: "bucket".into(), object: "k00".into(), ..Default::default() }.into());
    let job = job_of("tail-not-found", expire_of("bucket", vec![retaining(1)]), submitter_of(&server, &root_credentials()));
    let outcome = job.expire.as_ref().unwrap().start(&Ctx::background(), faulty.clone(), &job, server.app).await;
    assert!(outcome.is_ok(), "{outcome:?}");
}
