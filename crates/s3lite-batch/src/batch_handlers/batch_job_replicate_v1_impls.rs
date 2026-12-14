use crate::{
    AppState, AuthCtx, batch_job_replicate_resource_remote, BatchAuthzRequest, BatchJobInfo,
    BatchJobReplicateV1, BatchReplicationJobError, CaseInsensitiveMap, NULL_VERSION_ID,
    ObjectInfo, ObjectLayer, ReplState, RequestError,
};
use crate::batch_authz::BatchJobSubmitterPtr;
use crate::prelude::Result;
use std::sync::Arc;
use crate::internal::http as xhttp;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_ctx::Ctx;
use crate::pkg::policy;
use crate::batch_handlers::replication_run::{RemoteEndpoint, ReplicationEnv, ReplicationRun};
use crate::batch_handlers::constants::BATCH_REPL_JOB_API_VERSION;
use crate::batch_handlers::batch_object::notify_endpoint;
use crate::batch_handlers::batch_spawn::{local_bucket_versioning, remote_bucket_versioning};
use crate::batch_handlers::batch_job_request::{BatchJobRequest, ensure_local_bucket_name};
use crate::batch_handlers::pull_copy::PullCopy;
use crate::batch_handlers::push_copy::PushCopy;

impl BatchJobReplicateV1 {
// Notify notifies notification endpoint if configured regarding job failure or success.
    pub async fn notify(&self, replication: &ReplState, ctx: &Ctx, info: &BatchJobInfo) -> Result<()> {
        notify_endpoint(replication, ctx, info, &self.flags.notify.endpoint, &self.flags.notify.token).await
    }
}

impl BatchJobReplicateV1 {
// ReplicateFromSource copies one version from the remote source to the local
    // target. A write that would replace a version protected by Object Lock
    // returns ObjectLocked and leaves it.
    pub async fn replicate_from_source(&self, env: &ReplicationEnv<'_>, source: &ObjectInfo) -> Result<()> {
        let target_object = if self.target.prefix.is_empty() { source.name.clone() } else { path_join(&[&self.target.prefix, &source.name]) };
        let version_id = if self.involves_s3() { String::new() } else { source.version_id.clone() };
        let principal = env.actor.sub.principal(AuthCtx::of(env.actor.app), env.ctx).await?;
        let copy = PullCopy { replication: self, env, source, principal, target_object, version_id };
        if source.delete_marker { copy.replicate_delete_marker().await } else { copy.replicate_version().await }
    }
}

impl BatchJobReplicateV1 {
// pushAuthzRequests are the reads of one source version that a push copies to
    // the target: the version itself, and its tags, retention and legal hold.
    pub fn push_authz_requests(&self, object: &ObjectInfo) -> Vec<BatchAuthzRequest> {
        let version_id = if object.version_id.is_empty() { NULL_VERSION_ID.to_string() } else { object.version_id.clone() };
        let metadata = CaseInsensitiveMap(&object.user_defined);
        let has_retention = metadata.lookup(xhttp::AMZ_OBJECT_LOCK_MODE).1 || metadata.lookup(xhttp::AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE).1;
        let mut actions = vec![policy::GET_OBJECT_ACTION, policy::GET_OBJECT_VERSION_ACTION];
        if !object.user_tags.is_empty() {
            actions.extend([policy::GET_OBJECT_TAGGING_ACTION, policy::GET_OBJECT_VERSION_TAGGING_ACTION]);
        }
        actions.extend(has_retention.then_some(policy::GET_OBJECT_RETENTION_ACTION));
        actions.extend(metadata.lookup(xhttp::AMZ_OBJECT_LOCK_LEGAL_HOLD).1.then_some(policy::GET_OBJECT_LEGAL_HOLD_ACTION));
        let template = BatchAuthzRequest { bucket: self.source.bucket.clone(), object: object.name.clone(), version_id, tags: object.user_tags.clone(), ..Default::default() };
        actions.into_iter().map(|action| BatchAuthzRequest { action, ..template.clone() }).collect()
    }

// ReplicateToTarget read from source and replicate to configured target
    pub async fn replicate_to_target(&self, env: &ReplicationEnv<'_>, source: &ObjectInfo, retry: bool) -> Result<()> {
        let principal = env.actor.sub.principal(AuthCtx::of(env.actor.app), env.ctx).await?;
        let copy = PushCopy { replication: self, env, source, principal, retry };
        if source.delete_marker || !source.version_purge_status.empty() {
            return copy.replicate_delete().await;
        }
        if copy.retrying() && copy.already_copied().await {
            return Ok(());
        }
        copy.copy_object().await
    }
}

impl BatchJobReplicateV1 {
// Start starts the batch replication job, resumes if there was a pending job via "job.ID"
    pub async fn start(&self, ctx: &Ctx, api: Arc<dyn ObjectLayer>, job: Arc<BatchJobRequest>, app: &'static AppState) -> Result<()> {
        match ReplicationRun::begin(self, ctx, api, job, app).await? {
            Some(run) => Arc::new(run).run(ctx).await,
            None => Ok(()),
        }
    }
}

impl BatchJobReplicateV1 {
// Validate validates the job definition input
    pub async fn ensure_valid(&mut self, replication: &ReplState, ctx: &Ctx, job: &BatchJobRequest, object_layer: &dyn ObjectLayer) -> Result<()> {
        self.ensure_buckets_and_endpoints_set()?;
        self.ensure_local_bucket_names()?;

        let remote_to_local = !self.source.endpoint.is_empty();
        let local_bucket = if remote_to_local { &self.target.bucket } else { &self.source.bucket };
        let local_versioning = local_bucket_versioning(ctx, object_layer, local_bucket).await?;

        self.ensure_details_valid()?;

        let (remote, remote_bucket) = if remote_to_local {
            (RemoteEndpoint::of_source(&self.source), &self.source.bucket)
        } else {
            (RemoteEndpoint::of_target(&self.target), &self.target.bucket)
        };
        let core = self.connect(remote, replication, &job.id)?;
        let remote_versioning = remote_bucket_versioning(ctx, &core, remote_bucket).await?;
        // if both source and target are s3.lite instances
        let both_remote = self.target.type_ == batch_job_replicate_resource_remote() && self.source.type_ == batch_job_replicate_resource_remote();
        // If source has versioning enabled, target must have versioning enabled
        let versioning_mismatch = if remote_to_local { !local_versioning && remote_versioning } else { local_versioning && !remote_versioning };
        if both_remote && versioning_mismatch {
            let description = format!("The source '{}' has versioning enabled, target '{}' must have versioning enabled", self.source.bucket, self.target.bucket);
            return Err(BatchReplicationJobError::new("InvalidBucketState", description, ::http::StatusCode::BAD_REQUEST).into());
        }

        self.clnt = Some(Arc::new(core));
        Ok(())
    }

/// The side the run takes from this server, and a side without an endpoint, name a bucket of this server; the name of the
    /// other one is for its own server to judge.
    pub(crate) fn ensure_local_bucket_names(&self) -> Result<()> {
        let pulls = self.remote_to_local();
        let sides = [(&self.source.endpoint, &self.source.bucket, !pulls), (&self.target.endpoint, &self.target.bucket, pulls)];
        sides.into_iter().filter(|(endpoint, _, local)| *local || endpoint.is_empty()).try_for_each(|(_, bucket, _)| ensure_local_bucket_name(bucket))
    }

// The API version, the endpoints, the credentials and the bucket names of the job make sense together.
    fn ensure_buckets_and_endpoints_set(&self) -> Result<()> {
        let invalid = self.api_version != BATCH_REPL_JOB_API_VERSION
            || (!self.source.endpoint.is_empty() && !self.target.endpoint.is_empty())
            || (self.source.creds.empty() && self.target.creds.empty())
            || (self.source.bucket.is_empty() || self.target.bucket.is_empty());
        if invalid {
            return Err(RequestError::InvalidArgument.into());
        }
        Ok(())
    }

// The types, credentials, paths and filters of the job are valid.
    fn ensure_details_valid(&self) -> Result<()> {
        let (source, target) = (&self.source, &self.target);
        source.type_.ensure_valid()?;
        source.snowball.ensure_valid()?;
        if !source.creds.empty() {
            source.creds.ensure_valid()?;
        }
        // Credentials come with the endpoint of the side they are for.
        let source_creds_without_endpoint = source.endpoint.is_empty() && !source.creds.empty();
        let target_creds_without_endpoint = target.endpoint.is_empty() && !target.creds.empty();
        let source_path_invalid = !source.endpoint.is_empty() && !source.type_.is_srv() && !source.valid_path();
        let target_path_invalid = !target.endpoint.is_empty() && !target.type_.is_srv() && !target.valid_path();
        if target_creds_without_endpoint || source_creds_without_endpoint || source_path_invalid || target_path_invalid {
            return Err(RequestError::InvalidArgument.into());
        }
        if !target.creds.empty() {
            target.creds.ensure_valid()?;
        }
        target.type_.ensure_valid()?;
        for filter in self.flags.filter.tags.iter().chain(self.flags.filter.metadata.iter()) {
            filter.ensure_valid()?;
        }
        self.flags.retry.ensure_valid()
    }
}

#[cfg(test)]
#[path = "batch_job_replicate_v1_impls_tests.rs"]
mod batch_job_replicate_v1_impls_tests;
