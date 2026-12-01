use crate::batch_authz::BatchJobSubmitterPtr;
use s3lite_request_auth::ObjectInfoEncRange;
use crate::prelude::Result;
use crate::{
    AppState, AuthCtx, BatchJobSubmitter, BatchRotatePools, CopySpec, GetObjectReader,
    KeyRotation, NULL_VERSION_ID, ObjectInfo, ObjectLayer, ObjectLocked, ObjectOptions,
    ObjectRef, PoolsHandle, ReadRequest, SealRequest, encode_dir_object,
    enforce_retention_for_deletion, has_internal_prefix, metadata_encrypter,
    new_encrypt_reader, new_put_obj_reader, rotate_key_with_target_with,
};
use std::sync::Arc;
use std::collections::HashMap;
use s3lite_ctx::Ctx;
use crate::internal::{crypto, hash, kms};
use crate::batch_rotate::constants::{ERR_BATCH_ROTATE_MOVING, SSEKMS};
use crate::batch_rotate::batch_rotate::{batch_authoritative_version, batch_rotate_read, keep_tags_and_expiry, replace_encryption_metadata};
use crate::batch_rotate::batch_job_key_rotate_v1::BatchJobKeyRotateV1;
use crate::batch_rotate::new_encryption::NewEncryption;
use crate::batch_rotate::rewrite_plan::RewritePlan;
use crate::batch_rotate::batch_rotate_src_reader::BatchRotateSrcReader;
use crate::batch_rotate::batch_rotate_shared_hash::BatchRotateSharedHash;
use crate::batch_rotate::batch_rotate_tagged::BatchRotateTagged;
use crate::chain::continue_with;

/// The rewrite of one object, under its write lock, with the new key of a rotation job.
pub struct ObjectRewrite<'a> {
    pub rotate: &'a BatchJobKeyRotateV1,
    pub ctx: &'a Ctx,
    pub api: &'a dyn ObjectLayer,
    pub app: &'static AppState,
    pub sse_kms: bool,
    pub versioned: bool,
    pub version_suspended: bool,
}

impl ObjectRewrite<'_> {
pub(super) async fn run(&self, submitter: &BatchJobSubmitter, listed: &ObjectInfo) -> Result<()> {
        let (current, pool) = batch_rotate_read(self.pools().as_deref().map(|pools| pools as &dyn BatchRotatePools), self.ctx, self.api, &self.rotate.bucket, &listed.name, self.options_of(&listed.version_id)).await?;
        self.rewrite(submitter, &listed.name, current, pool).await
    }

/// Rewrites the version `current` of the object `name`, as it was read from the pool `pool` (-1: no pools layer).
    pub async fn rewrite(&self, submitter: &BatchJobSubmitter, name: &str, current: ObjectInfo, pool: i64) -> Result<()> {
        let bucket = &self.rotate.bucket;
        // Decide on the version as it is under the lock that the rewrite holds,
        // before any key is requested, with the metadata of all its copies.
        let logical = batch_authoritative_version(self.pools().as_deref().map(|pools| pools as &dyn BatchRotatePools), self.ctx, bucket, name, current.clone()).await;
        continue_with(logical, |logical| self.rewrite_decided(submitter, current, pool, logical)).await
    }

/// Rewrites the version `current` once `logical`, the version as all its copies describe it, is known.
    async fn rewrite_decided(&self, submitter: &BatchJobSubmitter, current: ObjectInfo, pool: i64, logical: ObjectInfo) -> Result<()> {
        let bucket = &self.rotate.bucket;
        if enforce_retention_for_deletion(self.ctx, &logical) {
            return Err(ObjectLocked { bucket: bucket.clone(), object: current.name.clone(), version_id: current.version_id.clone(), ..Default::default() }.into());
        }
        self.authorize(submitter, [&current, &logical]).await?;
        let mut plan = RewritePlan { destination: self.options_of(&current.version_id), object: current.duplicate(), pool, encryption: self.new_encryption().await? };
        if plan.object.legacy {
            self.reencrypt_data(&mut plan).await?;
        } else {
            self.rotate_metadata(&mut plan).await?;
        }
        keep_tags_and_expiry(&mut plan.object);
        self.copy_over(plan).await
    }

pub fn options_of(&self, version_id: &str) -> ObjectOptions {
        ObjectOptions { version_id: version_id.to_string(), versioned: self.versioned, version_suspended: self.version_suspended, no_lock: true, ..Default::default() }
    }

/// Authorizes the copy that is read and rewritten, and the version as all its copies describe it.
    async fn authorize(&self, submitter: &BatchJobSubmitter, versions: [&ObjectInfo; 2]) -> Result<()> {
        let principal = Some(submitter.clone()).principal(AuthCtx::of(self.app), self.ctx).await?;
        for version in versions {
            for request in self.rotate.rotate_authz_requests(version) {
                principal.authorize(request).await?;
            }
        }
        Ok(())
    }

pub async fn new_encryption(&self) -> Result<NewEncryption> {
        let requested = &self.rotate.encryption;
        let kms_target = self.sse_kms || requested.type_ == SSEKMS;
        if requested.type_ != SSEKMS {
            return Ok(NewEncryption { kms_target, key_id: String::new(), context: kms::Context::default(), replace_context: false });
        }
        let context = requested.validate(self.app.host_ports()).await?;
        let key_id = requested.key.strip_prefix(crypto::ARN_PREFIX).unwrap_or(&requested.key).to_string();
        Ok(NewEncryption { kms_target, key_id, context, replace_context: !requested.context.is_empty() })
    }

/// Rotates a version whose data is encrypted with the legacy scheme: its data is read and written again.
    pub async fn reencrypt_data(&self, plan: &mut RewritePlan) -> Result<()> {
        self.carry_over_kms_context(plan)?;
        let source = self.open_source(plan).await?;
        // (The size of a version that was just opened is read from its own metadata.)
        let size = source.obj_info.get_actual_size();
        let raw = size.and_then(|actual_size| hash::new_reader(self.ctx, Box::new(BatchRotateSrcReader(source)), hash::Options { size: actual_size, actual_size, ..Default::default() }).map(|raw_reader| (actual_size, raw_reader)));
        continue_with(raw, |(actual_size, raw_reader)| self.reencrypt_read(plan, Arc::new(raw_reader), actual_size)).await
    }

/// The data of the version is read through `raw_reader`, encrypted with the new key and put in place of the stored data.
    async fn reencrypt_read(&self, plan: &mut RewritePlan, raw_reader: Arc<hash::Reader>, actual_size: i64) -> Result<()> {
        let mut put_reader = new_put_obj_reader(raw_reader.clone());
        let mut metadata: HashMap<String, String> = HashMap::new();
        let content = Box::new(BatchRotateSharedHash(raw_reader.clone()));
        let sealed = new_encrypt_reader(self.app.host_ports(), &self.ctx.to_token(), content, self.seal_request(plan), &mut metadata).await;
        continue_with(sealed, |(encrypting, object_key)| async move {
            let object = &mut plan.object;
            replace_encryption_metadata(&mut object.user_defined, metadata);
            let target_size = ObjectInfo { size: actual_size, ..Default::default() }.encrypted_size();
            let wrapped = BatchRotateTagged { inner: encrypting, tag: raw_reader };
            // (Neither reader carries a digest to check, which is all that can make creating one fail.)
            let encrypted = hash::new_reader(self.ctx, Box::new(wrapped), hash::Options { size: target_size, actual_size, ..Default::default() }).and_then(|hashed| put_reader.with_encryption(Arc::new(hashed), &object_key).map(drop));
            let (versioned, destination) = (self.versioned || self.version_suspended, &mut plan.destination);
            encrypted.map(|()| {
                object.put_obj_reader = Some(Arc::new(put_reader));
                object.metadata_only = false;
                object.key_rotation = true;
                destination.encrypt_fn = Some(metadata_encrypter(object_key));
                if destination.version_id.is_empty() && versioned {
                    destination.version_id = NULL_VERSION_ID.to_string();
                }
            })
        })
        .await
    }

fn seal_request<'p>(&'p self, plan: &'p RewritePlan) -> SealRequest<'p> {
        SealRequest {
            kind: Some(plan.encryption.kind()),
            key_id: &plan.encryption.key_id,
            key: &[],
            bucket: &self.rotate.bucket,
            object: &plan.object.name,
            crypto_ctx: plan.encryption.context.clone(),
        }
    }

/// An SSE-KMS version that is not given a context keeps the one it has.
    pub fn carry_over_kms_context(&self, plan: &mut RewritePlan) -> Result<()> {
        // (A version that is SSE-KMS makes the target SSE-KMS, and a target without a context replacing the stored one has none.)
        if self.sse_kms && !plan.encryption.replace_context {
            let (_, _, _, context) = crypto::S3KMS.parse_metadata(&plan.object.user_defined)?;
            plan.encryption.context = context.unwrap_or_default();
        }
        Ok(())
    }

async fn open_source(&self, plan: &RewritePlan) -> Result<GetObjectReader> {
        let object = &plan.object;
        let bucket = &self.rotate.bucket;
        let read_opts = ObjectOptions { no_audit_log: true, ..self.options_of(&object.version_id) };
        match self.pools() {
            Some(pools) if plan.pool >= 0 => pools.open_pool_source(plan.pool as usize, bucket, &encode_dir_object(&object.name), read_opts).await,
            _ => self.api.get_object_n_info(self.ctx, ObjectRef::new(bucket, &object.name), ReadRequest { rs: None, headers: ::http::HeaderMap::new() }, read_opts).await,
        }
    }

/// The pool layer, when the process state has one.
    pub(super) fn pools(&self) -> Option<Arc<dyn PoolsHandle>> {
        self.app.infra.pools.clone()
    }

async fn rotate_metadata(&self, plan: &mut RewritePlan) -> Result<()> {
        let object = &mut plan.object;
        let mut metadata: HashMap<String, String> = object.user_defined.iter().filter(|(key, _)| has_internal_prefix(key)).map(|(key, value)| (key.clone(), value.clone())).collect();
        let encryption = &plan.encryption;
        let rotation = KeyRotation {
            old_key: &[],
            target_kind: Some(encryption.kind()),
            new_key_id: &encryption.key_id,
            new_key: &[],
            bucket: &self.rotate.bucket,
            object: &object.name,
            crypto_ctx: encryption.context.clone(),
            replace_context: encryption.replace_context,
        };
        rotate_key_with_target_with(self.app.host_ports(), self.ctx, rotation, &mut metadata).await?;
        // Since we are rotating the keys, make sure to update the metadata.
        object.metadata_only = true;
        object.key_rotation = true;
        for sealed in [crypto::META_SEALED_KEY_S3, crypto::META_SEALED_KEY_KMS, crypto::META_KEY_ID, crypto::META_DATA_ENCRYPTION_KEY, crypto::META_CONTEXT] {
            object.user_defined.remove(sealed);
        }
        object.user_defined.extend(metadata);
        Ok(())
    }

pub async fn copy_over(&self, plan: RewritePlan) -> Result<()> {
        match self.pools() {
            Some(pools) if plan.pool >= 0 => self.copy_in_pool(pools.as_ref(), plan).await,
            _ => {
                let bucket = &self.rotate.bucket;
                let name = plan.object.name.clone();
                let source_opts = ObjectOptions { version_id: plan.object.version_id.clone(), ..Default::default() };
                self.api.copy_object(self.ctx, CopySpec { src_bucket: bucket, src_object: &name, dst_bucket: bucket, dst_object: &name, src_info: plan.object, src_opts: source_opts, dst_opts: plan.destination }).await?;
                Ok(())
            }
        }
    }

/// Rewrites the copy that was read and authorized. The pools layer would route the rewrite by the latest version of
    /// the key, which can be in a pool that holds another write of this version ID.
    async fn copy_in_pool(&self, pools: &dyn BatchRotatePools, plan: RewritePlan) -> Result<()> {
        let pool = plan.pool as usize;
        // Check the pool's state again where the pools layer checks it,
        // right before the write: a move can have started since the read.
        if pools.pool_is_moving(pool) {
            return Err(ERR_BATCH_ROTATE_MOVING.clone().into());
        }
        let bucket = &self.rotate.bucket;
        let name = encode_dir_object(&plan.object.name);
        let source_opts = ObjectOptions { version_id: plan.object.version_id.clone(), ..Default::default() };
        pools.copy_in_pool(pool, bucket, &name, plan.object, source_opts, plan.destination).await
    }
}

#[cfg(test)]
#[path = "object_rewrite_tests.rs"]
mod object_rewrite_tests;
