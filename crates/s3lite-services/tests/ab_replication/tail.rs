//! The corners of the replication jobs that a storage that fails and a cluster that changes reach: definitions that cannot be
//! checked, a multipart upload that cannot be aborted, a listing that is gone, a job that is run by the pool.
use crate::common::*;
use crate::memory_s3::ObjectSpec;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use s3lite_testkit::faulty_objects::FaultyObjects;
use std::time::Duration;

const S3: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_S3;

async fn validate(env: &Env, mut definition: BatchJobReplicateV1) -> Result<BatchJobReplicateV1> {
    let job = request_of("validation", &definition, env.root_submitter());
    definition.ensure_valid(&env.server.app.repl, &Ctx::background(), &job, &*env.server.objects()).await?;
    Ok(definition)
}

async fn pull_env(tag: &str) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("dest", true, false).await;
    env.remote.make_bucket("src", true);
    env
}

async fn push_env(tag: &str) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("local", false, false).await;
    env.remote.make_bucket("remote", false);
    env
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_definition_that_cannot_be_checked_against_both_ends_is_refused() {
    let env = pull_env("tail-validate").await;
    env.local_bucket("local", true, false).await;
    env.remote.make_bucket("remote", true);

    // an endpoint that is no address
    let mut pull = Plan::pull(batch_job_replicate_resource_remote(), "remote", "local").definition(&env);
    pull.source.endpoint = "http://".into();
    assert!(validate(&env, pull).await.is_err());

    // credentials of the source without an endpoint
    let mut headless = Plan::pull(batch_job_replicate_resource_remote(), "remote", "local").definition(&env);
    headless.source.endpoint.clear();
    headless.source.bucket = "local".into();
    assert!(validate(&env, headless).await.is_err());

    // a path style of the target that is not on, off or auto, and credentials of the target that are no credentials
    let mut push = Plan::push(batch_job_replicate_resource_remote(), "local", "remote").definition(&env);
    push.target.type_ = S3;
    push.target.path = "sideways".into();
    assert!(validate(&env, push).await.is_err());
    let mut push = Plan::push(batch_job_replicate_resource_remote(), "local", "remote").definition(&env);
    push.target.creds.access_key = "ab".into();
    assert!(validate(&env, push).await.is_err());

    // a local bucket that cannot be looked at
    let faulty = FaultyObjects::install(env.server.app);
    faulty.fail("get_bucket_info");
    assert!(validate(&env, Plan::push(batch_job_replicate_resource_remote(), "local", "remote").definition(&env)).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notification_to_an_endpoint_that_is_no_address_fails() {
    let env = Env::start("tail-notify").await;
    let ended = notify_endpoint(&env.server.app.repl, &Ctx::background(), &BatchJobInfo::default(), "http://not a host/", "").await;
    assert!(ended.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_upload_that_cannot_be_aborted_is_tried_three_times_and_the_object_fails() {
    let env = pull_env("tail-abort").await;
    env.remote.put("src", "big", ObjectSpec::multipart(&[b"aa", b"bb"]).version(&version(1)));
    let faulty = FaultyObjects::install(env.server.app);
    faulty.fail("abort_multipart_upload");
    run(&env, "tail-abort", &Plan::pull(batch_job_replicate_resource_remote(), "src", "dest")).await.unwrap();
    let outcome = report(&env, "tail-abort");
    assert_eq!((outcome.objects, outcome.objects_failed), (0, 1), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_source_that_is_gone_ends_a_push_with_the_error_and_a_listing_that_fails_pauses_it() {
    let env = push_env("tail-push-listing").await;
    env.server.put_object("local", "a", b"1").await;
    let faulty = FaultyObjects::install(env.server.app);

    faulty.fail_with("walk", || BucketNotFound { bucket: "local".into(), ..Default::default() }.into());
    let ended = run(&env, "tail-push-gone", &Plan::push(batch_job_replicate_resource_remote(), "local", "remote")).await.unwrap_err();
    assert!(is_err_bucket_not_found(&ended), "{ended}");

    faulty.fail("walk");
    let paused = run(&env, "tail-push-fails", &Plan::push(batch_job_replicate_resource_remote(), "local", "remote")).await.unwrap_err();
    assert!(is_batch_job_unavailable(&paused), "{paused}");
    assert!(env.remote.keys("remote").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_that_cannot_save_its_pause_while_the_iam_is_away_is_not_started() {
    let env = push_env("tail-no-iam").await;
    env.server.put_object("local", "a", b"1").await;
    let faulty = FaultyObjects::install(env.server.app);
    let iam = env.server.app.iam.iam_sys.as_ref();
    env.server.app.iam.iam_sys.svc_set(None);
    faulty.fail("put_object");
    let started = run(&env, "tail-no-iam", &Plan::push(batch_job_replicate_resource_remote(), "local", "remote")).await;
    env.server.app.iam.iam_sys.svc_set(iam);
    assert!(started.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replication_job_is_run_by_a_worker_of_the_pool() {
    let env = pull_env("tail-pool").await;
    env.remote.put("src", "a", ObjectSpec::new(b"one").version(&version(1)));
    let pool = new_batch_job_pool(Ctx::background().child(), env.server.objects(), 1, env.server.app);
    let definition = Plan::pull(batch_job_replicate_resource_remote(), "src", "dest").definition(&env);
    pool.queue_job(request_of("tail-pool", &definition, env.root_submitter())).unwrap();
    let done = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let finished = env.server.app.batch.job_metrics().metrics.read().get("tail-pool").is_some_and(|info| info.complete);
            if finished {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await;
    pool.ctx.cancel();
    assert!(done.is_ok(), "the job completed");
    assert!(env.local_info("dest", "a").await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_whose_iam_goes_away_while_it_copies_is_paused() {
    let env = pull_env("tail-iam-away").await;
    for index in 0..40 {
        env.remote.put("src", &format!("k{index:02}"), ObjectSpec::new(b"x").version(&version(index + 1)));
    }
    env.server.app.batch.batch_config.write().replication_workers_wait = Duration::from_millis(100);
    let faulty = FaultyObjects::install(env.server.app);
    let (app, iam) = (env.server.app, env.server.app.iam.iam_sys.as_ref());
    // the IAM is gone once the first object is written: the objects that follow cannot be authorized
    faulty.on_call("put_object", move || app.iam.iam_sys.svc_set(None));
    let ended = run(&env, "tail-iam-away", &Plan::pull(batch_job_replicate_resource_remote(), "src", "dest")).await;
    env.server.app.iam.iam_sys.svc_set(iam);
    env.server.app.batch.batch_config.write().replication_workers_wait = Duration::ZERO;
    let paused = ended.unwrap_err();
    assert!(is_batch_job_unavailable(&paused), "{paused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_and_a_pull_go_through_a_cluster_without_a_pool_layer() {
    let env = push_env("tail-no-pools").await;
    env.server.put_object("local", "a", b"1").await;
    env.local_bucket("dest", false, false).await;
    env.remote.make_bucket("src", false);
    env.remote.put("src", "b", ObjectSpec::new(b"2"));
    let pools = env.server.app.infra.pools.as_ref();
    env.server.app.infra.pools.svc_set(None);
    let pushed = run(&env, "tail-no-pools-push", &Plan::push(batch_job_replicate_resource_remote(), "local", "remote")).await;
    let pulled = run(&env, "tail-no-pools-pull", &Plan::pull(S3, "src", "dest")).await;
    env.server.app.infra.pools.svc_set(pools);
    pushed.unwrap();
    pulled.unwrap();
    assert_eq!(env.remote.latest("remote", "a").unwrap().data(), b"1");
    assert!(env.local_info("dest", "b").await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_whose_recorded_lock_times_are_no_times_fails_the_push_of_it() {
    let env = push_env("tail-bad-lock").await;
    let stamp = format!("{}{}", s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX_LOWER, s3lite_types::reloc::replication::OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP);
    let user_defined = std::collections::HashMap::from([("x-amz-object-lock-legal-hold".to_string(), "ON".to_string()), (stamp, "yesterday".to_string())]);
    env.server.put_object_with("local", "held", b"data", ObjectOptions { user_defined, ..Default::default() }).await;
    run(&env, "tail-bad-lock", &Plan::push(batch_job_replicate_resource_remote(), "local", "remote")).await.unwrap();
    let outcome = report(&env, "tail-bad-lock");
    assert_eq!((outcome.objects, outcome.objects_failed), (0, 1), "{outcome:?}");
    assert!(env.remote.keys("remote").is_empty());
}
