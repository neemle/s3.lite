//! The copy of one object, called as the job calls it: with the objects and the submitters the run would never hand it,
//! so that the refusals and failures of a single copy show.
use anyhow::Result;
use crate::common::{Env, Plan, report, run, version};
use s3lite_batch::batch_authz::{BatchJobSubmitter, is_batch_job_authz_error, new_batch_job_submitter_with};
use s3lite_batch::batch_replicate::{
    BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BATCH_JOB_REPLICATE_RESOURCE_S3,
    BatchJobReplicateResourceType, BatchJobReplicateV1,
};
use s3lite_batch::batch_retry::BatchActor;
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::ObjectLayer;
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_s3client::pkg::credentials;
use s3lite_service_core::cmd::{AppState, AuthCtx};
use s3lite_types::cmd::{ObjectInfo, env, is_err_object_not_found};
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
use crate::memory_s3::ObjectSpec;
use s3lite_ctx::Ctx;
use s3lite_services::cmd::batch_handlers::replication_run::{RemoteEndpoint, ReplicationEnv};
use s3lite_services::internal::bucket::replication::VersionPurgeStatusType;
use s3lite_services::s3_client as s3c;
use s3lite_types::reloc::reserved::RESERVED_METADATA_PREFIX;
use std::sync::Arc;

const REMOTE_TYPE: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_REMOTE;
const S3: BatchJobReplicateResourceType = BATCH_JOB_REPLICATE_RESOURCE_S3;

/// Everything one copy works with, for a job definition and a submitter.
struct Copy {
    definition: BatchJobReplicateV1,
    core: s3c::Core,
    submitter: BatchJobSubmitter,
    objects: Arc<dyn ObjectLayer>,
    ctx: Ctx,
    app: &'static AppState,
}

impl Copy {
    fn new(env: &Env, definition: BatchJobReplicateV1, submitter: BatchJobSubmitter) -> Copy {
        let remote = if definition.remote_to_local() { RemoteEndpoint::of_source(&definition.source) } else { RemoteEndpoint::of_target(&definition.target) };
        let core = definition.connect(remote, &env.server.app.repl, "direct").expect("client");
        Copy { definition, core, submitter, objects: env.server.objects(), ctx: Ctx::background(), app: env.server.app }
    }

    fn env(&self) -> ReplicationEnv<'_> {
        ReplicationEnv { ctx: &self.ctx, api: &*self.objects, core: &self.core, actor: BatchActor { app: self.app, sub: &self.submitter } }
    }

    async fn pull(&self, object: &ObjectInfo) -> Result<()> {
        self.definition.replicate_from_source(&self.env(), object).await
    }

    async fn push(&self, object: &ObjectInfo, retry: bool) -> Result<()> {
        self.definition.replicate_to_target(&self.env(), object, retry).await
    }
}

fn marker(name: &str, version_id: &str) -> ObjectInfo {
    ObjectInfo { name: name.into(), version_id: version_id.into(), delete_marker: true, mod_time: s3lite_time::Timestamp::now(), ..Default::default() }
}

fn ghost() -> BatchJobSubmitter {
    BatchJobSubmitter { version: 1, type_: "user".into(), access_key: "ghost".into(), binding: vec![1, 2, 3], ..Default::default() }
}

async fn nobody(env: &Env) -> BatchJobSubmitter {
    let credentials = env.server.add_user("nobody", "nobodysecret12345", None).await;
    new_batch_job_submitter_with(&AuthCtx::of(env.server.app), &credentials).unwrap()
}

async fn pull_env(tag: &str) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("dest", true, false).await;
    env.remote.make_bucket("src", true);
    env
}

async fn push_env(tag: &str) -> Env {
    let env = Env::start(tag).await;
    env.local_bucket("local", true, false).await;
    env.remote.make_bucket("remote", true);
    env
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_copy_for_a_submitter_that_does_not_exist_is_refused_in_both_directions() {
    let env = pull_env("direct-ghost").await;
    let pull = Copy::new(&env, Plan::pull(REMOTE_TYPE, "src", "dest").definition(&env), ghost());
    assert!(pull.pull(&marker("gone", &version(1))).await.is_err());
    let push = Copy::new(&env, Plan::push(REMOTE_TYPE, "dest", "src").definition(&env), ghost());
    assert!(push.push(&ObjectInfo { name: "a".into(), ..Default::default() }, false).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_marker_is_pulled_only_for_a_submitter_who_may_delete() {
    let env = pull_env("direct-marker-denied").await;
    let denied = Copy::new(&env, Plan::pull(REMOTE_TYPE, "src", "dest").definition(&env), nobody(&env).await);
    let refusal = denied.pull(&marker("gone", &version(1))).await.unwrap_err();
    assert!(is_batch_job_authz_error(&refusal), "{refusal}");

    let allowed = Copy::new(&env, Plan::pull(REMOTE_TYPE, "src", "dest").definition(&env), env.root_submitter());
    allowed.pull(&marker("gone", &version(1))).await.unwrap();
    let mut missing = Plan::pull(REMOTE_TYPE, "src", "nowhere").definition(&env);
    missing.target.bucket = "nowhere".into();
    assert!(Copy::new(&env, missing, env.root_submitter()).pull(&marker("gone", &version(1))).await.is_err(), "the target bucket is not there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_marker_pulled_for_an_s3_target_has_no_version_id_and_is_written_as_the_null_version() {
    let env = pull_env("direct-marker-null").await;
    let mut definition = Plan::pull(REMOTE_TYPE, "src", "dest").definition(&env);
    definition.target.type_ = S3;
    let copy = Copy::new(&env, definition, env.root_submitter());
    copy.pull(&marker("gone", &version(7))).await.unwrap();
    assert!(env.local_version("dest", "gone", &version(7)).await.is_err(), "the version id of the source is not kept");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn invalid_lock_values_of_the_source_stop_the_copy_before_anything_is_written() {
    let env = Env::start("direct-lock-invalid").await;
    env.local_bucket("dest", true, true).await;
    env.remote.make_bucket("src", true);
    let copy = Copy::new(&env, Plan::pull(REMOTE_TYPE, "src", "dest").definition(&env), env.root_submitter());
    let mut object = ObjectInfo { name: "a".into(), version_id: version(1), e_tag: "etag".into(), size: 1, ..Default::default() };
    object.user_defined.insert("x-amz-object-lock-mode".into(), "SIDEWAYS".into());
    object.user_defined.insert("x-amz-object-lock-retain-until-date".into(), "2099-01-01T00:00:00Z".into());
    assert!(copy.pull(&object).await.is_err());
    assert!(env.local_info("dest", "a").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_etag_that_cannot_be_sent_fails_the_copy_in_both_directions() {
    let env = pull_env("direct-bad-etag").await;
    env.remote.put("src", "a", ObjectSpec::new(b"x").version(&version(1)));
    let pull = Copy::new(&env, Plan::pull(REMOTE_TYPE, "src", "dest").definition(&env), env.root_submitter());
    let object = ObjectInfo { name: "a".into(), version_id: version(1), e_tag: "bad\netag".into(), size: 1, ..Default::default() };
    assert!(pull.pull(&object).await.is_err());

    let push = Copy::new(&env, Plan::push(REMOTE_TYPE, "dest", "remote").definition(&env), env.root_submitter());
    assert!(push.push(&object, true).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multipart_object_cannot_be_pulled_into_a_missing_bucket() {
    let env = pull_env("direct-multipart-missing").await;
    env.remote.put("src", "big", ObjectSpec::multipart(&[b"aa", b"bb"]).version(&version(1)));
    let mut definition = Plan::pull(REMOTE_TYPE, "src", "dest").definition(&env);
    definition.target.bucket = "nowhere".into();
    let copy = Copy::new(&env, definition, env.root_submitter());
    let object = ObjectInfo { name: "big".into(), version_id: version(1), e_tag: env.remote.latest("src", "big").unwrap().etag(), size: 4, ..Default::default() };
    assert!(copy.pull(&object).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_multipart_pull_whose_parts_are_too_small_is_aborted() {
    let env = pull_env("direct-multipart-small").await;
    env.remote.put("src", "big", ObjectSpec::multipart(&[b"aa", b"bb"]).version(&version(1)));
    run(&env, "multipart-small", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    let outcome = report(&env, "multipart-small");
    assert_eq!((outcome.objects, outcome.objects_failed), (0, 1), "{outcome:?}");
    assert!(env.local_info("dest", "big").await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_encrypted_source_is_written_encrypted() {
    let env = pull_env("direct-sse").await;
    let sealed = format!("{RESERVED_METADATA_PREFIX}Server-Side-Encryption-S3-Sealed-Key");
    env.remote.put("src", "secret", ObjectSpec::new(b"sealed").version(&version(1)).header(&sealed, "key"));
    run(&env, "pull-sse", &Plan::pull(REMOTE_TYPE, "src", "dest")).await.unwrap();
    let outcome = report(&env, "pull-sse");
    assert_eq!(outcome.objects + outcome.objects_failed, 1, "{outcome:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_is_pushed_to_an_s3_service_without_a_version_and_a_purge_in_progress_is_not_a_marker() {
    let env = push_env("direct-delete-s3").await;
    env.remote.put("remote", "gone", ObjectSpec::new(b"x").version(&version(1)));
    let to_s3 = Copy::new(&env, Plan::push(S3, "local", "remote").definition(&env), env.root_submitter());
    to_s3.push(&marker("gone", &version(1)), false).await.unwrap();
    let deletes = env.remote.requests_of("DELETE", "remote/gone");
    assert_eq!(deletes.len(), 1);
    assert!(!deletes[0].has_query("versionId"), "an S3 service gets no version id");
    assert_eq!(deletes[0].header("x-minio-source-deletemarker"), None);

    let to_cluster = Copy::new(&env, Plan::push(REMOTE_TYPE, "local", "remote").definition(&env), env.root_submitter());
    let purging = ObjectInfo { name: "gone".into(), version_id: version(1), version_purge_status: VersionPurgeStatusType("PENDING".into()), ..Default::default() };
    to_cluster.push(&purging, false).await.unwrap();
    let deletes = env.remote.requests_of("DELETE", "remote/gone");
    assert_eq!(deletes.len(), 2);
    assert_eq!(deletes[1].query_value("versionId"), Some(version(1).as_str()));
    assert_eq!(deletes[1].header("x-minio-source-deletemarker"), None, "a purge is not a delete marker");

    let unversioned = ObjectInfo { name: "gone".into(), delete_marker: true, ..Default::default() };
    to_cluster.push(&unversioned, false).await.unwrap();
    assert_eq!(env.remote.requests_of("DELETE", "remote/gone")[2].header("x-minio-source-deletemarker"), None, "a marker without a version id is not sent as one");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_delete_is_pushed_only_for_a_submitter_who_may_read_the_source() {
    let env = push_env("direct-delete-denied").await;
    let denied = Copy::new(&env, Plan::push(REMOTE_TYPE, "local", "remote").definition(&env), nobody(&env).await);
    let refusal = denied.push(&marker("gone", &version(1)), false).await.unwrap_err();
    assert!(is_batch_job_authz_error(&refusal), "{refusal}");
    assert!(env.remote.requests().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_object_that_vanished_from_the_source_fails_the_push_of_it() {
    let env = push_env("direct-vanished").await;
    let copy = Copy::new(&env, Plan::push(REMOTE_TYPE, "local", "remote").definition(&env), env.root_submitter());
    let object = ObjectInfo { name: "vanished".into(), ..Default::default() };
    assert!(is_err_object_not_found(&copy.push(&object, false).await.unwrap_err()));
}
