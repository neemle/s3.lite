//! The validation of a replication job definition: what the definition names, how the buckets at both ends fit together.
use anyhow::Result;
use crate::common::{Env, Plan, remote_credentials, request_of};
use s3lite_batch::batch_handlers::{BatchJobPrefix, BatchJobRequest};
use s3lite_batch::batch_replicate::{
    BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BATCH_JOB_REPLICATE_RESOURCE_S3,
    BatchJobReplicateCredentials, BatchJobReplicateResourceType, BatchJobReplicateV1,
};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::batch_types::BatchReplicationJobError;
use s3lite_types::cmd::env;
use s3lite_types::domain::types::batch_job_common_types::{BatchJobKV, BatchJobYamlErr};
use s3lite_types::domain::types::typed_errors::RequestError;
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
use s3lite_ctx::Ctx;
use crate::memory_s3::FailRule;

async fn validate(env: &Env, mut definition: BatchJobReplicateV1) -> Result<BatchJobReplicateV1> {
    let job = request_of("validation", &definition, env.root_submitter());
    definition.ensure_valid(&env.server.app.repl, &Ctx::background(), &job, &*env.server.objects()).await?;
    Ok(definition)
}

fn assert_invalid_argument(outcome: Result<BatchJobReplicateV1>, what: &str) {
    let error = outcome.err().unwrap_or_else(|| panic!("{what} is valid"));
    let refused = s3lite_errkit::has(&error, &RequestError::InvalidArgument) || s3lite_errkit::find::<_, BatchJobYamlErr>(&error).is_some();
    assert!(refused, "{what}: {error}");
}

fn job_error(outcome: Result<BatchJobReplicateV1>) -> BatchReplicationJobError {
    let error = outcome.err().expect("a refusal");
    s3lite_errkit::find::<_, BatchReplicationJobError>(&error).unwrap_or_else(|| panic!("not a job error: {error}")).clone()
}

async fn pull_env(tag: &str) -> (Env, Plan) {
    let env = Env::start(tag).await;
    env.local_bucket("local", true, false).await;
    env.remote.make_bucket("remote", true);
    let plan = Plan::pull(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "remote", "local");
    (env, plan)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_definition_of_a_pull_and_of_a_push_is_valid_and_keeps_its_client() {
    let (env, pull) = pull_env("repl-valid").await;
    let pulled = validate(&env, pull.definition(&env)).await.unwrap();
    assert!(pulled.clnt.is_some());
    let push = Plan::push(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "local", "remote");
    let pushed = validate(&env, push.definition(&env)).await.unwrap();
    assert!(pushed.clnt.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_definition_that_does_not_make_sense_is_refused() {
    let (env, pull) = pull_env("repl-nonsense").await;
    let valid = pull.definition(&env);
    let cases: Vec<(&str, Box<dyn Fn(&mut BatchJobReplicateV1)>)> = vec![
        ("another api version", Box::new(|definition| definition.api_version = "v2".into())),
        ("an endpoint at both ends", Box::new(|definition| definition.target.endpoint = "http://other.example".into())),
        ("no credentials at either end", Box::new(|definition| definition.source.creds = BatchJobReplicateCredentials::default())),
        ("no source bucket", Box::new(|definition| definition.source.bucket.clear())),
        ("no target bucket", Box::new(|definition| definition.target.bucket.clear())),
        ("credentials of the target without its endpoint", Box::new(|definition| definition.target.creds = remote_credentials())),
        ("an access key that is too short", Box::new(|definition| definition.source.creds.access_key = "ab".into())),
        ("a secret key that is too short", Box::new(|definition| definition.source.creds.secret_key = "short".into())),
        ("an unknown source type", Box::new(|definition| definition.source.type_ = BatchJobReplicateResourceType("ftp".into()))),
        ("an unknown target type", Box::new(|definition| definition.target.type_ = BatchJobReplicateResourceType("ftp".into()))),
        ("a source path of an S3 endpoint that is not on, off or auto", Box::new(|definition| {
            definition.source.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3;
            definition.source.path = "sideways".into();
        })),
        ("a snowball without a batch size", Box::new(|definition| definition.source.snowball.batch = Some(0))),
        ("a snowball with a size that is no size", Box::new(|definition| definition.source.snowball.smaller_than = Some("lots".into()))),
        ("a tag filter without a key", Box::new(|definition| definition.flags.filter.tags = vec![BatchJobKV::default()])),
        ("a metadata filter without a key", Box::new(|definition| definition.flags.filter.metadata = vec![BatchJobKV { value: "v".into(), ..Default::default() }])),
        ("a negative number of retries", Box::new(|definition| definition.flags.retry.attempts = -1)),
    ];
    for (what, spoil) in cases {
        let mut definition = valid.clone();
        spoil(&mut definition);
        assert_invalid_argument(validate(&env, definition).await, what);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_path_style_of_a_target_s3_endpoint_is_checked_only_for_an_endpoint() {
    let env = Env::start("repl-target-path").await;
    env.local_bucket("local", false, false).await;
    env.remote.make_bucket("remote", false);
    let mut definition = Plan::push(BATCH_JOB_REPLICATE_RESOURCE_S3, "local", "remote").definition(&env);
    definition.target.path = "sideways".into();
    assert_invalid_argument(validate(&env, definition.clone()).await, "a target path of an S3 endpoint");
    definition.target.path = "auto".into();
    validate(&env, definition).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_missing_bucket_at_either_end_is_named() {
    let (env, pull) = pull_env("repl-missing").await;
    let mut definition = pull.definition(&env);
    definition.target.bucket = "not-there".into();
    let refusal = job_error(validate(&env, definition).await);
    assert_eq!((refusal.code.as_str(), refusal.http_status_code), ("NoSuchSourceBucket", 404));

    let mut definition = pull.definition(&env);
    definition.source.bucket = "not-there".into();
    let refusal = job_error(validate(&env, definition).await);
    assert_eq!((refusal.code.as_str(), refusal.http_status_code), ("NoSuchTargetBucket", 404));

    let mut push = Plan::push(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "local", "remote").definition(&env);
    push.source.bucket = "not-there".into();
    assert_eq!(job_error(validate(&env, push).await).code, "NoSuchSourceBucket");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failure_to_ask_the_remote_bucket_is_not_taken_for_a_missing_bucket() {
    let (env, pull) = pull_env("repl-remote-failure").await;
    env.remote.fail(FailRule::new("GET", "remote", 500, "InternalError").with_query("versioning"));
    let error = validate(&env, pull.definition(&env)).await.err().expect("a failure");
    assert!(s3lite_errkit::find::<_, BatchReplicationJobError>(&error).is_none(), "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn versioning_must_agree_between_two_clusters_but_not_with_an_s3_service() {
    let env = Env::start("repl-versioning").await;
    env.local_bucket("plain", false, false).await;
    env.local_bucket("versioned", true, false).await;
    env.remote.make_bucket("remote-versioned", true);
    env.remote.make_bucket("remote-plain", false);

    // a pull: the source has versioning and the local target has none
    let pull = Plan::pull(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "remote-versioned", "plain");
    let refusal = job_error(validate(&env, pull.definition(&env)).await);
    assert_eq!((refusal.code.as_str(), refusal.http_status_code), ("InvalidBucketState", 400));
    assert!(refusal.description.contains("must have versioning enabled"));
    validate(&env, Plan::pull(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "remote-plain", "plain").definition(&env)).await.unwrap();
    validate(&env, Plan::pull(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "remote-plain", "versioned").definition(&env)).await.unwrap();
    validate(&env, Plan::pull(BATCH_JOB_REPLICATE_RESOURCE_S3, "remote-versioned", "plain").definition(&env)).await.unwrap();

    // a push: the local source has versioning and the remote target has none
    let push = Plan::push(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "versioned", "remote-plain");
    assert_eq!(job_error(validate(&env, push.definition(&env)).await).code, "InvalidBucketState");
    validate(&env, Plan::push(BATCH_JOB_REPLICATE_RESOURCE_REMOTE, "plain", "remote-versioned").definition(&env)).await.unwrap();
    validate(&env, Plan::push(BATCH_JOB_REPLICATE_RESOURCE_S3, "versioned", "remote-plain").definition(&env)).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_job_request_validates_the_definition_it_holds() {
    let (env, pull) = pull_env("repl-request").await;
    let ctx = Ctx::background();
    let mut request = request_of("by-request", &pull.definition(&env), env.root_submitter());
    request.ensure_valid(env.server.app, &ctx, &*env.server.objects()).await.unwrap();
    assert_eq!(request.type_(), s3lite_services::admin_types::BATCH_JOB_REPLICATE);
    request.replicate.as_mut().unwrap().api_version = "v9".into();
    assert!(request.ensure_valid(env.server.app, &ctx, &*env.server.objects()).await.is_err());
    let mut nothing = BatchJobRequest::default();
    assert!(nothing.ensure_valid(env.server.app, &ctx, &*env.server.objects()).await.is_err());
}

#[test]
fn the_error_of_a_job_reads_as_its_description() {
    let error = BatchReplicationJobError { code: "Code".into(), description: "what happened".into(), http_status_code: 400 };
    assert_eq!(error.error(), "what happened");
    assert_eq!(error.to_string(), "what happened");
}

#[test]
fn remote_to_local_follows_the_credentials_of_the_source() {
    let mut definition = BatchJobReplicateV1::default();
    assert!(!definition.remote_to_local());
    definition.source.creds = remote_credentials();
    assert!(definition.remote_to_local());
    assert!(!definition.involves_s3());
    definition.target.type_ = BATCH_JOB_REPLICATE_RESOURCE_S3;
    assert!(definition.involves_s3());
    assert_eq!(definition.listing_prefixes(), vec![String::new()]);
    definition.source.prefix = BatchJobPrefix(vec!["a/".into(), "b/".into()]);
    assert_eq!(definition.listing_prefixes(), vec!["a/".to_string(), "b/".to_string()]);
}
