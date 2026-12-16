use crate::prelude::Result;
use crate::{
    AppState, BATCH_EXPIRE_NAME, BATCH_KEY_ROTATION_NAME, BatchError, BatchJobExpire,
    BatchJobKeyRotateV1, BatchJobReplicateV1, BatchJobSubmitter, ConfigError, ObjectLayer,
    RequestError, admin_types, delete_config, is_err_object_not_found, read_config,
    save_config,
};
use s3lite_types::cmd::BucketNameInvalid;
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use anyhow::anyhow;
use s3lite_kernel::domain::kernel::bucketname;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::vendor::{self, Vendor};
use crate::batch_replicate::BATCH_JOB_REPLICATE_RESOURCE_REMOTE_NAME;
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::batch_handlers::constants::{BATCH_JOB_ENVELOPE, BATCH_JOB_REPORTS_PREFIX, BATCH_REPL_NAME};
use crate::batch_handlers::batch_object::{get_job_path, redact};
use crate::batch_handlers::batch_spawn::invalid_manifest;

/// Refuses a name for a bucket of this server that the S3 front refuses. The exemption of the system volume in
/// `check_bucket_name` is for the calls of the server itself, not for a name a job definition gives.
pub(crate) fn ensure_local_bucket_name(bucket: &str) -> Result<()> {
    bucketname::validate_strict(bucket).map_err(|_| BucketNameInvalid { bucket: bucket.to_string(), ..Default::default() }.into())
}

// BatchJobRequest this is an internal data structure not for external consumption.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobRequest {
    #[serde(rename = "name", default)]
    pub id: String,
    #[serde(rename = "user", default)]
    pub user: String,
    #[serde(rename = "started", default)]
    pub started: Timestamp,
    #[serde(rename = "replicate", default)]
    pub replicate: Option<BatchJobReplicateV1>,
    #[serde(rename = "keyrotate", default)]
    pub key_rotate: Option<BatchJobKeyRotateV1>,
    #[serde(rename = "expire", default)]
    pub expire: Option<BatchJobExpire>,
    // Submitter is the credential the job acts as. The server assigns it
    // at submission; a job definition cannot name it.
    #[serde(skip)]
    pub submitter: Option<Arc<BatchJobSubmitter>>,
    #[serde(skip)] // msg:"-"
    pub ctx: Ctx,
}

impl BatchJobRequest {
// redacted returns a copy of the job for output outside the server: the
    // describe response, logs and errors. The copy has no secret keys, session
    // tokens or notification tokens, and no submitter binding; the job itself,
    // which a run needs as it is, is not changed.
    pub fn redacted(&self) -> Result<BatchJobRequest> {
        let buffer = self.encode_msg(Vec::new());
        let mut copy = BatchJobRequest::default();
        copy.unmarshal_msg(&buffer).map(|_| without_secrets(copy))
    }
}

/// The job with the secrets of its definition replaced and without its submitter.
fn without_secrets(mut copy: BatchJobRequest) -> BatchJobRequest {
    copy.submitter = None;
    if let Some(replicate) = copy.replicate.as_mut() {
        redact(&mut replicate.source.creds.secret_key);
        redact(&mut replicate.source.creds.session_token);
        redact(&mut replicate.target.creds.secret_key);
        redact(&mut replicate.target.creds.session_token);
        redact(&mut replicate.flags.notify.token);
    }
    if let Some(key_rotate) = copy.key_rotate.as_mut() {
        redact(&mut key_rotate.flags.notify.token);
    }
    if let Some(expire) = copy.expire.as_mut() {
        redact(&mut expire.notification_cfg.token);
    }
    copy
}

impl BatchJobRequest {
    /// The bytes of the job on a volume of a server that runs with the vendor name `vendor`: a resource that is a server of
    /// the same product is named after the vendor there, as an older server of that name stores it.
    fn stored(&self, vendor: &Vendor) -> Vec<u8> {
        let mut record = self.clone();
        record.rename_resources(BATCH_JOB_REPLICATE_RESOURCE_REMOTE_NAME, vendor.name());
        let mut job: Vec<u8> = Vec::new();
        if self.submitter.is_some() {
            job.extend_from_slice(BATCH_JOB_ENVELOPE.as_bytes());
        }
        job.extend_from_slice(&record.encode_msg(Vec::new()));
        job
    }

    /// The job of the bytes [`Self::stored`] or an older server wrote.
    fn from_stored(mut job: &[u8], vendor: &Vendor) -> Result<Self> {
        if job.starts_with(b"SILO-BATCH") {
            job = job.strip_prefix(BATCH_JOB_ENVELOPE.as_bytes()).ok_or_else(|| invalid_manifest("unsupported batch job envelope version"))?;
        }
        let mut loaded = Self::default();
        loaded.unmarshal_msg(job).map_err(invalid_manifest)?;
        loaded.rename_resources(vendor.name(), BATCH_JOB_REPLICATE_RESOURCE_REMOTE_NAME);
        Ok(loaded)
    }

    fn rename_resources(&mut self, from: &str, to: &str) {
        let Some(replicate) = self.replicate.as_mut() else { return };
        for kind in [&mut replicate.source.type_, &mut replicate.target.type_] {
            if kind.0 == from {
                kind.0 = to.to_string().into();
            }
        }
    }
}

impl BatchJobRequest {
// Type returns type of batch job, currently only supports 'replicate'
    pub fn type_(&self) -> admin_types::BatchJobType {
        if self.replicate.is_some() {
            return admin_types::BATCH_JOB_REPLICATE;
        } else if self.key_rotate.is_some() {
            return admin_types::BATCH_JOB_KEY_ROTATE;
        } else if self.expire.is_some() {
            return admin_types::BATCH_JOB_EXPIRE;
        }
        admin_types::BatchJobType::from("unknown".to_string())
    }

// Validate validates the current job, used by 'save()' before
    // persisting the job request
    pub async fn ensure_valid(&mut self, app: &AppState, ctx: &Ctx, object_layer: &dyn ObjectLayer) -> Result<()> {
        let job = self.clone();
        if let Some(replicate) = self.replicate.as_mut() {
            return replicate.ensure_valid(&app.repl, ctx, &job, object_layer).await;
        }
        if let Some(key_rotate) = self.key_rotate.as_ref() {
            return key_rotate.ensure_valid(app.host_ports(), ctx, &job, object_layer).await;
        }
        if let Some(expire) = self.expire.as_ref() {
            return expire.ensure_valid(ctx, &job, object_layer).await;
        }
        Err(RequestError::InvalidArgument.into())
    }

/// The names of the buckets of this server that the job works on.
    pub(crate) fn ensure_local_bucket_names(&self) -> Result<()> {
        if let Some(replicate) = self.replicate.as_ref() {
            replicate.ensure_local_bucket_names()?;
        }
        if let Some(key_rotate) = self.key_rotate.as_ref() {
            ensure_local_bucket_name(&key_rotate.bucket)?;
        }
        self.expire.as_ref().map_or(Ok(()), |expire| ensure_local_bucket_name(&expire.bucket))
    }

pub async fn delete(&self, ctx: &Ctx, api: &dyn ObjectLayer) -> Result<()> {
        match delete_config(ctx, &api, &get_job_path(self)).await {
            // a manifest that is already gone is removed
            Err(err) if s3lite_errkit::has(&err, &ConfigError::NotFound) || is_err_object_not_found(&err) => Ok(()),
            removed => removed,
        }
    }

pub fn get_job_report_path(&self) -> Result<String> {
        let file_name = if self.replicate.is_some() {
            BATCH_REPL_NAME
        } else if self.key_rotate.is_some() {
            BATCH_KEY_ROTATION_NAME
        } else if self.expire.is_some() {
            BATCH_EXPIRE_NAME
        } else {
            return Err(anyhow!("unknown job type"));
        };
        Ok(path_join(&[BATCH_JOB_REPORTS_PREFIX, &self.id, file_name]))
    }

pub async fn save(&mut self, app: &AppState, ctx: &Ctx, api: &dyn ObjectLayer) -> Result<()> {
        if self.replicate.is_none() && self.key_rotate.is_none() && self.expire.is_none() {
            return Err(RequestError::InvalidArgument.into());
        }

        self.ensure_valid(app, ctx, api).await?;

        save_config(ctx, &api, &get_job_path(self), &self.stored(vendor::active())).await
    }

pub async fn load(&mut self, ctx: &Ctx, api: &dyn ObjectLayer, name: &str) -> Result<()> {
        let job = match read_config(ctx, &api, name).await {
            Ok(job) => job,
            Err(error) => {
                if s3lite_errkit::has(&error, &ConfigError::NotFound) {
                    return Err(BatchError::NoSuchJob.into());
                }
                return Err(error);
            }
        };

        let mut loaded = Self::from_stored(&job, vendor::active())?;
        loaded.ctx = std::mem::take(&mut self.ctx);
        *self = loaded;
        if self.id.is_empty() {
            return Err(invalid_manifest("missing job ID"));
        }
        Ok(())
    }
}
#[cfg(test)]
#[path = "batch_job_request_tests.rs"]
mod batch_job_request_tests;
#[cfg(test)]
#[path = "batch_job_stored_tests.rs"]
mod batch_job_stored_tests;
