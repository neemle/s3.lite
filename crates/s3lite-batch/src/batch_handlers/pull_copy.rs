use s3lite_service_core::internal::crypto::Type;
use crate::prelude::Result;
use std::sync::Arc;
use crate::{
    BatchAuthzRequest, BatchJobPrincipal, BatchJobReplicateV1, CompletePart, NULL_VERSION_ID,
    ObjectInfo, ObjectOptions, ObjectRef, PartRef, UploadRef, batch_log_if, clone_mss,
    error_resp_to_object_error, new_put_obj_reader,
};
use std::time::Duration;
use anyhow::anyhow;
use futures::TryFutureExt;
use crate::s3_client as s3c;
use s3lite_ctx::Ctx;
use crate::s3_client::pkg::encrypt;
use crate::internal::{crypto, hash};
use crate::pkg::policy;
use crate::domain::kernel::units;
use crate::batch_handlers::replication_run::ReplicationEnv;
use crate::batch_handlers::batch_object::{authorize_all, batch_pull_object_lock, multipart_part_count, pull_authz_requests};
use crate::batch_handlers::copied_lock::CopiedLock;
use crate::batch_handlers::pull_write::PullWrite;
use crate::chain::continue_with;

// The copy of one version from the remote source to the target bucket of this cluster.
pub(super) struct PullCopy<'a> {
    pub(super) replication: &'a BatchJobReplicateV1,
    pub(super) env: &'a ReplicationEnv<'a>,
    pub(super) source: &'a ObjectInfo,
    pub(super) principal: BatchJobPrincipal,
    pub(super) target_object: String,
    // The version ID the write keeps; none when the source or the target is an S3 service.
    pub(super) version_id: String,
}

impl PullCopy<'_> {
pub(super) fn target_bucket(&self) -> &str {
        &self.replication.target.bucket
    }

pub(super) async fn replicate_delete_marker(&self) -> Result<()> {
        let marker_version = if self.version_id.is_empty() { NULL_VERSION_ID.to_string() } else { self.version_id.clone() };
        let requests = [policy::DELETE_OBJECT_ACTION, policy::DELETE_OBJECT_VERSION_ACTION, policy::REPLICATE_DELETE_ACTION].map(|action| BatchAuthzRequest {
            action,
            bucket: self.target_bucket().to_string(),
            object: self.target_object.clone(),
            version_id: marker_version.clone(),
            tags_unknown: true,
            ..Default::default()
        });
        authorize_all(&self.principal, requests).await?;
        let options = ObjectOptions {
            version_id: self.version_id.clone(),
            // Since we are preserving a delete marker, we have to make sure this is always true.
            // regardless of the current configuration of the bucket we must preserve all versions
            // on the pool being batch replicated from source.
            versioned: true,
            m_time: self.source.mod_time,
            delete_marker: self.source.delete_marker,
            replication_request: true,
            // A new marker may hide a locked version; one that would replace
            // it is refused.
            refuse_locked_overwrite: true,
            ..Default::default()
        };
        self.env.api.delete_object(self.env.ctx, self.target_bucket(), &self.target_object, options).await?;
        Ok(())
    }

pub(super) async fn replicate_version(&self) -> Result<()> {
        let buckets = &self.env.actor.app.buckets;
        let mut user_defined = clone_mss(&self.source.user_defined);
        let copied_lock = batch_pull_object_lock(buckets, self.target_bucket(), &mut user_defined).await?;
        let mut options = ObjectOptions {
            version_id: self.version_id.clone(),
            versioned: buckets.bucket_versioning_sys.prefix_enabled(self.target_bucket(), &self.target_object).await,
            version_suspended: buckets.bucket_versioning_sys.prefix_suspended(self.target_bucket(), &self.target_object).await,
            m_time: self.source.mod_time,
            preserve_e_tag: self.source.e_tag.clone(),
            user_defined,
            // Checked with the commit, under the destination's write lock.
            refuse_locked_overwrite: true,
            ..Default::default()
        };
        if crypto::S3.is_encrypted(&self.source.user_defined) {
            options.server_side_encryption = Some(encrypt::new_sse());
        }
        self.authorize_write(&options, copied_lock).await?;
        match multipart_part_count(&self.source.e_tag)? {
            Some(parts_count) => self.copy_multipart(options, parts_count).await,
            None => self.copy_single(options).await,
        }
    }

async fn authorize_write(&self, options: &ObjectOptions, copied_lock: CopiedLock) -> Result<()> {
        // The version the write replaces or creates: the source's version ID it
        // keeps, or the null version of a destination that does not version
        // the key. A versioned destination gives a write without an ID a new one.
        let write_version = if self.version_id.is_empty() && !options.versioned { NULL_VERSION_ID } else { &self.version_id };
        let write = PullWrite {
            bucket: self.target_bucket(),
            object: &self.target_object,
            version_id: write_version,
            keeps_version: !self.version_id.is_empty(),
            user_defined: &options.user_defined,
            copied_lock,
        };
        authorize_all(&self.principal, pull_authz_requests(&write)).await
    }

// Opens the source version, or one part of it, matching the ETag listed.
    async fn open_source(&self, part_number: i32) -> Result<(s3c::Object, s3c::ObjectInfo)> {
        let source_bucket = &self.replication.source.bucket;
        let mut options = s3c::GetObjectOptions { version_id: self.source.version_id.clone(), part_number, ..Default::default() };
        let matched = options.set_match_e_tag(&self.source.e_tag).map(|()| options);
        futures::future::ready(matched)
            .and_then(|options| async move {
                match self.env.core.get_object(self.env.ctx, source_bucket, &self.source.name, options).await {
                    Ok((reader, info, _)) => Ok((reader, info)),
                    Err(error) => Err(error_resp_to_object_error(error, &[source_bucket, &self.source.name, &self.source.version_id])),
                }
            })
            .await
    }

async fn copy_single(&self, options: ObjectOptions) -> Result<()> {
        let ctx = self.env.ctx;
        let (reader, info) = self.open_source(0).await?;
        // (The size of the hashing reader is the size of the source that was just opened.)
        let hashed = hash::new_reader(ctx, Box::new(hash::PlainReader(Box::new(reader.clone()))), hash::Options { size: info.size, actual_size: info.size, ..Default::default() });
        let stored = continue_with(hashed, |hash_reader| async {
            let put_reader = new_put_obj_reader(Arc::new(hash_reader));
            self.env.api.put_object(ctx, ObjectRef::new(self.target_bucket(), &self.target_object), put_reader, options).await.map(drop)
        })
        .await;
        let _ = reader.close();
        stored
    }

async fn copy_multipart(&self, mut options: ObjectOptions, parts_count: i64) -> Result<()> {
        let upload = self.env.api.new_multipart_upload(&Ctx::background(), self.target_bucket(), &self.target_object, options.clone()).await?;
        let copied = self.copy_parts(&upload.upload_id, parts_count, &mut options).await;
        if copied.is_err() {
            // block and abort remote upload upon failure.
            self.abort_upload(&upload.upload_id).await;
        }
        copied
    }

async fn copy_parts(&self, upload_id: &str, parts_count: i64, options: &mut ObjectOptions) -> Result<()> {
        let mut uploaded_parts: Vec<CompletePart> = Vec::new();
        for part_number in 1..=parts_count {
            options.preserve_e_tag = String::new();
            uploaded_parts.push(self.copy_part(upload_id, part_number as i32, options).await?);
        }
        let upload = UploadRef::new(self.target_bucket(), &self.target_object, upload_id);
        self.env.api.complete_multipart_upload(self.env.ctx, upload, uploaded_parts, options.clone()).await?;
        Ok(())
    }

async fn copy_part(&self, upload_id: &str, part_number: i32, options: &ObjectOptions) -> Result<CompletePart> {
        let ctx = self.env.ctx;
        let (reader, info) = self.open_source(part_number).await?;
        let limited = std::io::Read::take(reader.clone(), info.size as u64);
        let hashed = hash::new_reader(ctx, Box::new(hash::PlainReader(Box::new(limited))), hash::Options { size: info.size, actual_size: info.size, ..Default::default() });
        let uploaded = continue_with(hashed, |hash_reader| async {
            let part_ref = PartRef { upload: UploadRef::new(self.target_bucket(), &self.target_object, upload_id), part_id: part_number };
            self.env.api.put_object_part(ctx, part_ref, new_put_obj_reader(Arc::new(hash_reader)), options.clone()).await.map(|part| CompletePart { part_number: part.part_number, e_tag: part.e_tag.clone(), ..Default::default() })
        })
        .await;
        let _ = reader.close();
        uploaded
    }

async fn abort_upload(&self, upload_id: &str) {
        let ctx = self.env.ctx;
        for attempt in 1..=3_i64 {
            let upload = UploadRef::new(self.target_bucket(), &self.target_object, upload_id);
            let Err(error) = self.env.api.abort_multipart_upload(ctx, upload, ObjectOptions::default()).await else {
                return;
            };
            let message = format!(
                "trying {}: Unable to cleanup failed multipart replication {} on remote {}/{}: {} - this may consume space on remote cluster",
                units::ordinal(attempt),
                upload_id,
                self.target_bucket(),
                self.target_object,
                error
            );
            batch_log_if(ctx, Some(&anyhow!(message)), &[]);
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}
