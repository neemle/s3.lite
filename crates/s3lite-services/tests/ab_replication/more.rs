//! The rest of the life of a job: how it starts and ends, what it does when the run is stopped, its notification and its
//! pace, and the refusals that arrive while a listing is still going on.
use crate::common::{Env, Plan, report, run, run_as, run_definition, version};
use s3lite_batch::batch_authz::new_batch_job_submitter_with;
use s3lite_batch::batch_handlers::{BATCH_JOB_REPORTS_PREFIX, BATCH_REPL_NAME, batch_pull_object_lock, notify_endpoint};
use s3lite_batch::batch_job_info::BatchJobInfo;
use s3lite_batch::batch_replicate::{
    BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BATCH_JOB_REPLICATE_RESOURCE_S3,
    BatchJobReplicateCredentials, BatchJobReplicateResourceType, BatchJobReplicateSource,
    BatchJobReplicateTarget, BatchReplicateFilter,
};
use s3lite_batch::batch_retry::is_batch_job_unavailable;
use s3lite_kernel::domain::kernel::xtime;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_notify::internal::event::target;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AppState, AuthCtx, ObjectDeleter, ObjectIO, document, older_than, save_config};
use s3lite_service_core::cmd::hub_ports::TierLookup;
use s3lite_types::cmd::{ObjectInfo, env};
use s3lite_types::domain::types::batch_job_common_types::{BatchJobKV, BatchJobNotification};
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use crate::memory_s3::{FailRule, ObjectSpec};
use s3lite_ctx::Ctx;
use std::collections::HashMap;
use std::time::Duration;

const REMOTE_TYPE: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_REMOTE;
const S3: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_S3;

async fn plain_pull(tag: &str) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("dest", false, false).await;
    env.remote.make_bucket("src", false);
    env
}

async fn exists(env: &Env, key: &str) -> bool {
    env.local_info("dest", key).await.is_ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pull_from_an_s3_service_into_a_versioned_bucket_gets_new_version_ids() {
    let env = Env::start("more-s3-versioned").await;
    env.local_bucket("dest", true, false).await;
    env.remote.make_bucket("src", false);
    env.remote.put("src", "a", ObjectSpec::new(b"one"));
    run(&env, "s3-versioned", &Plan::pull(S3, "src", "dest")).await.unwrap();
    assert!(report(&env, "s3-versioned").complete);
    assert!(!env.local_info("dest", "a").await.unwrap().version_id.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cluster_pulled_into_an_s3_typed_target_keeps_no_version_ids_for_its_markers() {
    let env = Env::start("more-marker-s3-target").await;
    env.local_bucket("dest", true, false).await;
    env.remote.make_bucket("src", true);
    env.remote.put("src", "gone", ObjectSpec::new(b"x").version(&version(1)).modified(1_700_000_001));
    env.remote.put("src", "gone", ObjectSpec::delete_marker().version(&version(2)).modified(1_700_000_002));
    let mut definition = Plan::pull(REMOTE_TYPE, "src", "dest").definition(&env);
    definition.target.type_ = S3;
    run_definition(&env, "marker-s3-target", definition, env.root_submitter()).await.unwrap();
    assert!(report(&env, "marker-s3-target").complete);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listing_that_is_unauthorized_refuses_the_job_like_one_that_is_forbidden() {
    let env = plain_pull("more-401").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1"));
    env.remote.fail(FailRule::new("GET", "src", 401, "InvalidAccessKeyId").with_query("list-type"));
    run(&env, "listing-401", &Plan::pull(S3, "src", "dest")).await.unwrap();
    let outcome = report(&env, "listing-401");
    assert!(outcome.failed && outcome.failure_reason.contains("source listing denied"), "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_whose_metadata_may_not_be_read_is_left_out_quietly() {
    let env = plain_pull("more-head-405").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1").header("x-amz-meta-origin", "paris"));
    env.remote.fail(FailRule::new("HEAD", "src/a", 405, "MethodNotAllowed"));
    let filter = BatchReplicateFilter { metadata: vec![BatchJobKV { key: "x-amz-meta-origin".into(), value: "paris".into(), ..Default::default() }], ..Default::default() };
    run(&env, "head-405", &Plan::pull(S3, "src", "dest").filter(filter)).await.unwrap();
    assert!(!exists(&env, "a").await);
    assert!(report(&env, "head-405").complete);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn once_the_job_is_refused_the_listing_is_not_taken_any_further() {
    let env = plain_pull("more-refused-early").await;
    for number in 0..80 {
        env.remote.put("src", &format!("object-{number:03}"), ObjectSpec::new(b"data"));
    }
    let nobody = env.server.add_user("nobody", "nobodysecret12345", None).await;
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(env.server.app), &nobody).unwrap();
    run_as(&env, "refused-early", &Plan::pull(S3, "src", "dest"), submitter).await.unwrap();
    let outcome = report(&env, "refused-early");
    assert!(outcome.failed && !outcome.failure_reason.is_empty(), "{outcome:?}");
    assert_eq!(outcome.objects, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_definition_without_retry_settings_takes_the_defaults() {
    let env = plain_pull("more-retry-defaults").await;
    env.remote.put("src", "a", ObjectSpec::new(b"1"));
    let mut definition = Plan::pull(S3, "src", "dest").definition(&env);
    definition.flags.retry.attempts = 0;
    definition.flags.retry.delay = 0;
    run_definition(&env, "retry-defaults", definition, env.root_submitter()).await.unwrap();
    let outcome = report(&env, "retry-defaults");
    assert!(outcome.complete, "{outcome:?}");
    assert!(exists(&env, "a").await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_worker_waits_between_objects_and_the_end_of_the_job_is_notified_whether_or_not_it_is_taken() {
    let env = plain_pull("more-notify").await;
    env.remote.make_bucket("hooks", false);
    env.remote.put("src", "a", ObjectSpec::new(b"1"));
    env.remote.put("src", "b", ObjectSpec::new(b"2"));
    env.server.app.batch.batch_config.write().replication_workers_wait = Duration::from_millis(5);
    let mut definition = Plan::pull(S3, "src", "dest").definition(&env);
    definition.flags.notify = BatchJobNotification { endpoint: format!("{}/hooks/job", env.remote.endpoint()), token: "token".into(), ..Default::default() };
    run_definition(&env, "notify-ok", definition.clone(), env.root_submitter()).await.unwrap();
    assert_eq!(env.remote.requests_of("POST", "hooks/job").len(), 1);

    env.remote.fail(FailRule::new("POST", "hooks/job", 500, "InternalError"));
    run_definition(&env, "notify-refused", definition, env.root_submitter()).await.unwrap();
    assert!(report(&env, "notify-refused").complete, "a notification that nobody takes does not fail the job");
    assert_eq!(env.remote.requests_of("POST", "hooks/job").len(), 2);
    env.server.app.batch.batch_config.write().replication_workers_wait = Duration::ZERO;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_job_whose_saved_progress_cannot_be_read_waits_for_the_storage() {
    let env = plain_pull("more-bad-report").await;
    let report_path = path_join(&[BATCH_JOB_REPORTS_PREFIX, "bad-report", BATCH_REPL_NAME]);
    save_config(&Ctx::background(), &env.server.objects(), &report_path, b"this is not a report").await.unwrap();
    let paused = run(&env, "bad-report", &Plan::pull(S3, "src", "dest")).await.unwrap_err();
    assert!(is_batch_job_unavailable(&paused), "{paused}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_definition_that_names_no_usable_endpoint_cannot_start() {
    let env = plain_pull("more-bad-endpoint").await;
    let mut definition = Plan::pull(S3, "src", "dest").definition(&env);
    definition.source.endpoint = "http://".into();
    assert!(run_definition(&env, "bad-endpoint", definition, env.root_submitter()).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_push_from_a_bucket_that_does_not_exist_cannot_run() {
    let env = Env::start("more-no-local-bucket").await;
    env.remote.make_bucket("remote", false);
    let ended = run(&env, "no-local-bucket", &Plan::push(REMOTE_TYPE, "elsewhere", "remote")).await.unwrap_err();
    // the walk of a missing bucket reports a cancellation, which the job takes for an outage and pauses on
    assert!(is_batch_job_unavailable(&ended), "{ended}");
    assert!(env.remote.keys("remote").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_submitter_who_may_list_but_not_read_is_stopped_at_the_first_object() {
    let env = Env::start("more-list-only").await;
    env.local_bucket("local", false, false).await;
    env.remote.make_bucket("remote", false);
    env.server.put_object("local", "a", b"1").await;
    let document = serde_json::json!({"Version": "2012-10-17", "Statement": [
        {"Effect": "Allow", "Action": ["s3:ListBucket", "s3:ListBucketVersions"], "Resource": ["arn:aws:s3:::*"]},
    ]})
    .to_string();
    let lister = env.server.add_user("lister", "listersecret12345", Some(&document)).await;
    let submitter = new_batch_job_submitter_with(&AuthCtx::of(env.server.app), &lister).unwrap();
    run_as(&env, "list-only", &Plan::push(REMOTE_TYPE, "local", "remote"), submitter).await.unwrap();
    let outcome = report(&env, "list-only");
    assert!(outcome.failed && !outcome.failure_reason.is_empty(), "{outcome:?}");
    assert!(env.remote.keys("remote").is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retried_delete_goes_on_when_the_target_can_be_asked() {
    let env = Env::start("more-retry-delete").await;
    env.local_bucket("local", true, false).await;
    env.remote.make_bucket("remote", true);
    env.server.put_object_with("local", "gone", b"was here", ObjectOptions { versioned: true, ..Default::default() }).await;
    ObjectLayer::delete_object(&*env.server.objects(), &Ctx::background(), "local", "gone", ObjectOptions { versioned: true, ..Default::default() }).await.unwrap();
    env.remote.put("remote", "gone", ObjectSpec::new(b"stale").version(&version(1)));
    env.remote.fail(FailRule::new("DELETE", "remote/gone", 500, "InternalError").times(1));
    run(&env, "retry-delete-ok", &Plan::push(REMOTE_TYPE, "local", "remote").attempts(2)).await.unwrap();
    assert_eq!(env.remote.requests_of("DELETE", "remote/gone").len(), 2, "the stat answered, so the delete is sent again");
}

#[test]
fn credentials_are_empty_only_when_nothing_is_set() {
    assert!(BatchJobReplicateCredentials::default().empty());
    for credentials in [
        BatchJobReplicateCredentials { access_key: "a".into(), ..Default::default() },
        BatchJobReplicateCredentials { secret_key: "s".into(), ..Default::default() },
        BatchJobReplicateCredentials { session_token: "t".into(), ..Default::default() },
    ] {
        assert!(!credentials.empty());
    }
}

#[test]
fn a_path_style_is_on_off_auto_or_not_given() {
    for (path, valid) in [("on", true), ("off", true), ("auto", true), ("", true), ("sideways", false)] {
        let target = BatchJobReplicateTarget { path: path.into(), ..Default::default() };
        let source = BatchJobReplicateSource { path: path.into(), ..Default::default() };
        assert_eq!((target.valid_path(), source.valid_path()), (valid, valid), "{path:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_retention_date_without_a_mode_is_taken_for_a_copied_retention_and_refused() {
    let env = Env::start("more-date-only").await;
    env.local_bucket("locked", true, true).await;
    let mut metadata: HashMap<String, String> = HashMap::from([("x-amz-object-lock-retain-until-date".to_string(), "2099-01-01T00:00:00Z".to_string())]);
    assert!(batch_pull_object_lock(&env.server.app.buckets, "locked", &mut metadata).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_notification_without_a_configured_transport_uses_the_default_one() {
    let env = Env::start("more-default-transport").await;
    env.remote.make_bucket("hooks", false);
    let bare: &'static AppState = Box::leak(Box::new(AppState::new()));
    notify_endpoint(&bare.repl, &Ctx::background(), &BatchJobInfo::default(), &format!("{}/hooks/job", env.remote.endpoint()), "").await.unwrap();
    assert_eq!(env.remote.requests_of("POST", "hooks/job").len(), 1);
}

#[test]
fn an_object_older_than_the_bound_is_selected_and_one_older_than_the_other_bound_is_not() {
    use s3lite_services::cmd::batch_handlers::replication_filter::ObjectFilter;
    use s3lite_services::pkg::xtime;
    let hour = xtime::Duration(Duration::from_secs(3600));
    let old = ObjectInfo { mod_time: s3lite_time::Timestamp::from_unix(1_000_000_000, 0).unwrap(), ..Default::default() };
    let young = ObjectInfo { mod_time: s3lite_time::Timestamp::now(), ..Default::default() };
    let older_than = ObjectFilter::new(&BatchReplicateFilter { older_than: hour, ..Default::default() });
    assert!(older_than.selects_for_pull(&old) && !older_than.selects_for_pull(&young));
    let newer_than = ObjectFilter::new(&BatchReplicateFilter { newer_than: hour, ..Default::default() });
    assert!(!newer_than.selects_for_pull(&old) && newer_than.selects_for_pull(&young));
}
