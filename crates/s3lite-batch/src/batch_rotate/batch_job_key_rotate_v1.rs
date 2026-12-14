use crate::{
    AppState, BatchActor, BatchAuthzRequest, BatchJobInfo, BatchJobInfoRef, BatchJobKV,
    BatchJobRequest, BucketOptions, EncryptionError, HostPorts, NULL_VERSION_ID, ObjectInfo,
    ObjectLayer, ReplState, RequestError, batch_load_and_authorize, encode_dir_object,
    is_err_bucket_not_found, notify_endpoint,
};
use crate::batch_ports::BatchSlots;
use crate::batch_handlers::ensure_local_bucket_name;
use s3lite_service_core::internal::crypto::Type;
use crate::prelude::Result;
use std::sync::Arc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use crate::internal::crypto;
use crate::pkg::policy;
use crate::batch_rotate::constants::{BATCH_KEY_ROTATE_API_VERSION, SSEKMS, SSES3};
use crate::batch_rotate::batch_job_key_rotate_encryption::BatchJobKeyRotateEncryption;
use crate::batch_rotate::batch_job_key_rotate_flags::BatchJobKeyRotateFlags;
use crate::batch_rotate::object_rewrite::ObjectRewrite;
use crate::batch_rotate::rotate_launch::RotateLaunch;
use crate::batch_rotate::rotate_run::RotateRun;
use crate::batch_rotate::batch_key_rotation_job_error::BatchKeyRotationJobError;

// BatchJobKeyRotateV1 v1 of batch key rotation job
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct BatchJobKeyRotateV1 {
    #[serde(rename = "apiVersion", default)]
    pub api_version: String,
    #[serde(rename = "flags", default)]
    pub flags: BatchJobKeyRotateFlags,
    #[serde(rename = "bucket", default)]
    pub bucket: String,
    #[serde(rename = "prefix", default)]
    pub prefix: String,
    #[serde(rename = "encryption", default)]
    pub encryption: BatchJobKeyRotateEncryption,
}

impl BatchJobKeyRotateV1 {
// Notify notifies notification endpoint if configured regarding job failure or success.
    pub async fn notify(&self, replication: &ReplState, ctx: &Ctx, ri: &BatchJobInfo) -> Result<()> {
        notify_endpoint(replication, ctx, ri, &self.flags.notify.endpoint, &self.flags.notify.token).await
    }
}

impl BatchJobKeyRotateV1 {
// rotateAuthzRequests are the actions of rotating one version: it is read and
    // written again in place with the new key.
    pub fn rotate_authz_requests(&self, object: &ObjectInfo) -> Vec<BatchAuthzRequest> {
        let version_id = if object.version_id.is_empty() { NULL_VERSION_ID.to_string() } else { object.version_id.clone() };
        let request_for = |action: policy::Action, values: HashMap<String, Vec<String>>| BatchAuthzRequest {
            action,
            bucket: self.bucket.clone(),
            object: object.name.clone(),
            version_id: version_id.clone(),
            tags: object.user_tags.clone(),
            values,
            ..Default::default()
        };
        vec![
            request_for(policy::GET_OBJECT_ACTION, HashMap::new()),
            request_for(policy::GET_OBJECT_VERSION_ACTION, HashMap::new()),
            request_for(policy::PUT_OBJECT_ACTION, self.rewrite_encryption_values(object)),
        ]
    }

/// The encryption the rewrite leaves: SSE-KMS takes the requested key, including when migrating an SSE-S3 version to
    /// SSE-KMS.
    fn rewrite_encryption_values(&self, object: &ObjectInfo) -> HashMap<String, Vec<String>> {
        let mut values: HashMap<String, Vec<String>> = HashMap::new();
        let requested = &self.encryption;
        if crypto::S3KMS.is_encrypted(&object.user_defined) || requested.type_ == SSEKMS {
            values.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION.to_lowercase(), vec![xhttp::AMZ_ENCRYPTION_KMS.to_string()]);
            if requested.type_ == SSEKMS && !requested.key.is_empty() {
                values.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION_KMS_ID.to_lowercase(), vec![requested.key.clone()]);
            }
        } else if crypto::S3.is_encrypted(&object.user_defined) {
            values.insert(xhttp::AMZ_SERVER_SIDE_ENCRYPTION.to_lowercase(), vec![xhttp::AMZ_ENCRYPTION_AES.to_string()]);
        }
        values
    }

/// Whether the encryption of the object allows a rotation, and whether it is SSE-KMS: an unencrypted object, and an
    /// SSE-KMS one when the job asks for SSE-S3, are not rotated.
    fn check_rotatable(&self, object: &ObjectInfo) -> Result<bool> {
        let sse_kms = crypto::S3KMS.is_encrypted(&object.user_defined);
        let sse_s3 = crypto::S3.is_encrypted(&object.user_defined);
        if (!sse_kms && !sse_s3) || (sse_kms && self.encryption.type_ == SSES3) {
            return Err(EncryptionError::InvalidEncryptionParameters.into());
        }
        Ok(sse_kms)
    }

// KeyRotate rotates encryption key of an object. A version that Object Lock
    // protects is not rewritten: it returns ObjectLocked.
    pub async fn key_rotate(&self, ctx: &Ctx, api: &dyn ObjectLayer, obj_info: ObjectInfo, who: BatchActor<'_>) -> Result<()> {
        let BatchActor { app, sub } = who;
        if obj_info.delete_marker || !obj_info.version_purge_status.empty() {
            return Ok(());
        }
        let sse_kms = self.check_rotatable(&obj_info)?;
        let versioning = &app.buckets.bucket_versioning_sys;
        let versioned = versioning.prefix_enabled(&self.bucket, &obj_info.name).await;
        let version_suspended = versioning.prefix_suspended(&self.bucket, &obj_info.name).await;

        // Lock the name writers lock: the stored name of a directory object.
        let lock = api.new_object_ns_lock(&self.bucket, &encode_dir_object(&obj_info.name));
        let lock_ctx = lock.get_lock(ctx, &app.infra.operation_timeout).await?;
        let locked = lock_ctx.context();
        let rewrite = ObjectRewrite { rotate: self, ctx: &locked, api, app, sse_kms, versioned, version_suspended };
        let result = rewrite.run(sub, &obj_info).await;
        lock.unlock_exclusive(lock_ctx);
        result
    }
}

impl BatchJobKeyRotateV1 {
// Start the batch key rottion job, resumes if there was a pending job via "job.ID"
    pub async fn start(&self, ctx: &Ctx, api: Arc<dyn ObjectLayer>, job: BatchJobRequest, app: &'static AppState) -> Result<()> {
        let mut info = BatchJobInfo {
            job_id: job.id.clone(),
            job_type: job.type_().to_string(),
            start_time: job.started,
            ..Default::default()
        };
        if !batch_load_and_authorize(&mut info, ctx, &*api, &job, app).await? {
            return Ok(());
        }
        app.batch.job_metrics().save(&job.id, &info);
        let info = BatchJobInfoRef::new(info);
        let run = Arc::new(RotateRun::new(self, RotateLaunch { ctx, api, job, app, info })?);
        let outcome = run.execute().await;
        run.ctx.cancel();
        outcome
    }
}

impl BatchJobKeyRotateV1 {
// Validate validates the job definition input
    pub async fn ensure_valid(&self, config: HostPorts<'_>, ctx: &Ctx, _job: &BatchJobRequest, object_layer: &dyn ObjectLayer) -> Result<()> {
        // if r == nil { return nil } -- receiver is never nil in Rust
        if self.api_version != BATCH_KEY_ROTATE_API_VERSION || self.bucket.is_empty() {
            return Err(RequestError::InvalidArgument.into());
        }
        ensure_local_bucket_name(&self.bucket)?;
        if let Err(error) = object_layer.get_bucket_info(ctx, &self.bucket, BucketOptions::default()).await {
            if is_err_bucket_not_found(&error) {
                return Err(BatchKeyRotationJobError::new("The specified source bucket does not exist").into());
            }
            return Err(error);
        }
        if config.kms.kms().is_none() {
            return Err(EncryptionError::KMSNotConfigured.into());
        }
        self.encryption.ensure_valid(config).await?;
        self.flags.filter.tags.iter().chain(&self.flags.filter.metadata).try_for_each(BatchJobKV::ensure_valid)?;
        self.flags.retry.ensure_valid()
    }
}

#[cfg(test)]
#[path = "batch_job_key_rotate_v1_tests.rs"]
mod batch_job_key_rotate_v1_tests;
