//! What the replication tests share: a server of this cluster next to an in-memory remote S3, the definition of a job in
//! either direction, running it, and reading what it reports and what it left in the local buckets.
use anyhow::Result;
use s3lite_batch::batch_authz::{BatchJobSubmitter, new_batch_job_submitter_with};
use s3lite_batch::batch_handlers::{BatchJobPrefix, BatchJobRequest};
use s3lite_batch::batch_ports::BatchSlots;
use s3lite_batch::batch_replicate::{
    BATCH_JOB_REPLICATE_RESOURCE_REMOTE, BatchJobReplicateCredentials, BatchJobReplicateFlags,
    BatchJobReplicateResourceType, BatchJobReplicateSource, BatchJobReplicateTarget,
    BatchJobReplicateV1, BatchReplicateFilter,
};
use s3lite_metrics::metrics;
use s3lite_notify::internal::event::target;
use s3lite_ports::cmd::object_api_interface::{MakeBucketOptions, ObjectOptions};
use s3lite_ports::ports::cluster::PeerS3Client;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef, ReadRequest};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_service_core::cmd::{AuthCtx, ObjectIO};
use s3lite_types::cmd::{ObjectInfo, env};
use s3lite_types::domain::types::batch_job_common_types::{BatchJobRetry, BatchJobSnowball};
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
use s3lite_services::internal::auth;
use crate::memory_s3::MemoryS3;
use s3lite_testkit::services_server::{ROOT_ACCESS_KEY, ROOT_SECRET_KEY, TestServer};
use std::sync::Arc;
use tokio::io::AsyncReadExt;

pub const REMOTE_ACCESS: &str = "remoteaccess";
pub const REMOTE_SECRET: &str = "remotesecret123";

/// A cluster and a remote S3 that jobs copy between.
pub struct Env {
    pub server: TestServer,
    pub remote: MemoryS3,
}

impl Env {
    pub async fn start(tag: &str) -> Env {
        Env { server: TestServer::start(tag).await, remote: MemoryS3::start().await }
    }

    /// A bucket of this cluster; `versioned` also for a bucket with Object Lock.
    pub async fn local_bucket(&self, name: &str, versioned: bool, locked: bool) {
        let options = MakeBucketOptions { versioning_enabled: versioned || locked, lock_enabled: locked, ..Default::default() };
        self.server.objects().make_bucket(&Ctx::background(), name, options).await.expect("bucket");
    }

    pub async fn local_info(&self, bucket: &str, key: &str) -> Result<ObjectInfo> {
        self.server.objects().get_object_info(&Ctx::background(), bucket, key, ObjectOptions::default()).await
    }

    pub async fn local_version(&self, bucket: &str, key: &str, version_id: &str) -> Result<ObjectInfo> {
        self.server.objects().get_object_info(&Ctx::background(), bucket, key, ObjectOptions { version_id: version_id.to_string(), ..Default::default() }).await
    }

    pub async fn local_body(&self, bucket: &str, key: &str) -> Vec<u8> {
        let request = ReadRequest { rs: None, headers: ::http::HeaderMap::new() };
        let mut reader = ObjectLayer::get_object_n_info(&*self.server.objects(), &Ctx::background(), ObjectRef::new(bucket, key), request, ObjectOptions::default()).await.expect("object");
        let mut body = Vec::new();
        reader.reader.read_to_end(&mut body).await.expect("body");
        body
    }

    pub fn root_submitter(&self) -> BatchJobSubmitter {
        let root = auth::Credentials { access_key: ROOT_ACCESS_KEY.into(), secret_key: ROOT_SECRET_KEY.into(), ..Default::default() };
        new_batch_job_submitter_with(&AuthCtx::of(self.server.app), &root).expect("submitter")
    }
}

pub fn remote_credentials() -> BatchJobReplicateCredentials {
    BatchJobReplicateCredentials { access_key: REMOTE_ACCESS.into(), secret_key: REMOTE_SECRET.into(), session_token: String::new() }
}

/// The options of the snowball a job definition gets from the admin API.
pub fn snowball_defaults() -> BatchJobSnowball {
    BatchJobSnowball { disable: Some(false), batch: Some(100), in_memory: Some(true), compress: Some(false), smaller_than: Some("5MiB".into()), skip_errs: Some(true), ..Default::default() }
}

/// A job under construction: the buckets and kinds of both ends, the prefixes and the filter.
#[derive(Clone)]
pub struct Plan {
    pub pull: bool,
    pub remote_type: BatchJobReplicateResourceType,
    pub local_bucket: String,
    pub remote_bucket: String,
    pub source_prefixes: Vec<String>,
    pub target_prefix: String,
    pub filter: BatchReplicateFilter,
    pub attempts: i64,
}

impl Plan {
    /// Remote S3 into a bucket of this cluster.
    pub fn pull(remote_type: BatchJobReplicateResourceType, remote_bucket: &str, local_bucket: &str) -> Plan {
        Plan { pull: true, remote_type, local_bucket: local_bucket.into(), remote_bucket: remote_bucket.into(), source_prefixes: Vec::new(), target_prefix: String::new(), filter: BatchReplicateFilter::default(), attempts: 1 }
    }

    /// A bucket of this cluster to the remote S3.
    pub fn push(remote_type: BatchJobReplicateResourceType, local_bucket: &str, remote_bucket: &str) -> Plan {
        Plan { pull: false, ..Plan::pull(remote_type, remote_bucket, local_bucket) }
    }

    pub fn prefixes(mut self, prefixes: &[&str]) -> Plan {
        self.source_prefixes = prefixes.iter().map(|prefix| prefix.to_string()).collect();
        self
    }

    pub fn target_prefix(mut self, prefix: &str) -> Plan {
        self.target_prefix = prefix.to_string();
        self
    }

    pub fn filter(mut self, filter: BatchReplicateFilter) -> Plan {
        self.filter = filter;
        self
    }

    pub fn attempts(mut self, attempts: i64) -> Plan {
        self.attempts = attempts;
        self
    }

    pub fn definition(&self, env: &Env) -> BatchJobReplicateV1 {
        let remote_end_point = env.remote.endpoint();
        let flags = BatchJobReplicateFlags { filter: self.filter.clone(), retry: BatchJobRetry { attempts: self.attempts, delay: 1_000_000, ..Default::default() }, ..Default::default() };
        let (source, target) = if self.pull {
            (
                BatchJobReplicateSource {
                    type_: self.remote_type.clone(),
                    bucket: self.remote_bucket.clone(),
                    prefix: BatchJobPrefix(self.source_prefixes.clone()),
                    endpoint: remote_end_point,
                    path: "on".into(),
                    creds: remote_credentials(),
                    snowball: snowball_defaults(),
                },
                BatchJobReplicateTarget { type_: BATCH_JOB_REPLICATE_RESOURCE_REMOTE, bucket: self.local_bucket.clone(), prefix: self.target_prefix.clone(), ..Default::default() },
            )
        } else {
            (
                BatchJobReplicateSource { type_: BATCH_JOB_REPLICATE_RESOURCE_REMOTE, bucket: self.local_bucket.clone(), prefix: BatchJobPrefix(self.source_prefixes.clone()), snowball: snowball_defaults(), ..Default::default() },
                BatchJobReplicateTarget {
                    type_: self.remote_type.clone(),
                    bucket: self.remote_bucket.clone(),
                    prefix: self.target_prefix.clone(),
                    endpoint: remote_end_point,
                    path: "on".into(),
                    creds: remote_credentials(),
                },
            )
        };
        BatchJobReplicateV1 { api_version: "v1".into(), flags, target, source, clnt: None }
    }
}

pub fn request_of(id: &str, definition: &BatchJobReplicateV1, submitter: BatchJobSubmitter) -> BatchJobRequest {
    BatchJobRequest { id: id.into(), user: "root".into(), started: s3lite_time::Timestamp::now(), replicate: Some(definition.clone()), submitter: Some(Arc::new(submitter)), ..Default::default() }
}

/// Runs the job to its end.
pub async fn run(env: &Env, id: &str, plan: &Plan) -> Result<()> {
    run_as(env, id, plan, env.root_submitter()).await
}

pub async fn run_as(env: &Env, id: &str, plan: &Plan, submitter: BatchJobSubmitter) -> Result<()> {
    run_definition(env, id, plan.definition(env), submitter).await
}

/// Runs a job of a definition the plan does not describe.
pub async fn run_definition(env: &Env, id: &str, definition: BatchJobReplicateV1, submitter: BatchJobSubmitter) -> Result<()> {
    let job = Arc::new(request_of(id, &definition, submitter));
    definition.start(&Ctx::background(), env.server.objects(), job, env.server.app).await
}

/// What a job reports of itself.
#[derive(Debug, Default)]
pub struct Report {
    pub objects: i64,
    pub delete_markers: i64,
    pub objects_failed: i64,
    pub versions_skipped_locked: i64,
    pub complete: bool,
    pub failed: bool,
    pub failure_reason: String,
    pub bucket: String,
}

pub fn report(env: &Env, id: &str) -> Report {
    let job_metrics = env.server.app.batch.job_metrics();
    let metrics = job_metrics.metrics.read();
    let info = metrics.get(id).unwrap_or_else(|| panic!("no report of job {id}"));
    Report {
        objects: info.objects,
        delete_markers: info.delete_markers,
        objects_failed: info.objects_failed,
        versions_skipped_locked: info.versions_skipped_locked,
        complete: info.complete,
        failed: info.failed,
        failure_reason: info.failure_reason.clone(),
        bucket: info.bucket.clone(),
    }
}

/// The value of a metadata entry of a local object whatever the case of its name.
pub fn entry_of(info: &ObjectInfo, name: &str) -> Option<String> {
    info.user_defined.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.clone())
}

/// A version ID the object layer accepts.
pub fn version(number: u32) -> String {
    format!("00000000-0000-4000-8000-{number:012}")
}
