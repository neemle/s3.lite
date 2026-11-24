//! The stored state of a copied object: the metadata (directive, storage class), the tags and their time stamps, the object
//! lock, the replica and replication markers and the compression entries; checked against the self-copy rule.
use crate::copy::{Job, Lock};
use crate::copy_meta::{destination_metadata, destination_tags, meta_replace, replica_markers, stamp_tags, stored_stamp, tag_replace, TagState};
use crate::copy_src::verdict;
use crate::errors::from_code;
use crate::put_lock;
use crate::write::Write;
use s3lite_ports::cmd::object_api_interface::GetObjectInfoFn;
use s3lite_services::cmd::{
    authorize_request_with_tags_with, filter_replication_status_metadata, new_obj_sweeper, ObjSweeper,
    replica_stored_object_info, stored_object_lock_state, with_scoped_req_object, AuthCtx, ObjectInfoMustReplicate, TagCtx,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::crypto;
use s3lite_services::internal::bucket::replication;
use s3lite_services::pkg::policy;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{APIErrorCode, ERR_INVALID_COPY_DEST};
use s3lite_types::reloc::replication::{OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP, OBJECT_LOCK_RETENTION_TIMESTAMP, TAGGING_TIMESTAMP};
use s3lite_types::reloc::reserved::{RESERVED_METADATA_PREFIX, RESERVED_METADATA_PREFIX_LOWER};
use s3s::S3Result;
use std::sync::Arc;

/// PutObject on the destination with the given tags as the request tags of the policy.
pub(crate) async fn authorize_tags(writer: &Write, tags: &str) -> APIErrorCode {
    let auth = AuthCtx::of(writer.state);
    with_scoped_req_object(&writer.cx.ctx, &writer.bucket, &writer.key, "", || {
        authorize_request_with_tags_with(&auth, &writer.cx.ctx, &writer.head, policy::PUT_OBJECT_ACTION, TagCtx { existing: "", request: Some(tags) })
    })
    .await
}

/// `GetObjectInfo` under the locks the copy holds (the lock is not taken again).
fn info_fn(writer: &Write, lock: &Lock) -> GetObjectInfoFn {
    let (objects, ctx) = (writer.cx.objects.clone(), lock.ctx.clone());
    Arc::new(move |_ctx, bucket, object, mut options| {
        let (objects, ctx) = (objects.clone(), ctx.clone());
        Box::pin(async move {
            options.no_lock = true;
            objects.get_object_info(&ctx, &bucket, &object, options).await
        })
    })
}

fn stamp_key(name: &str) -> String {
    format!("{RESERVED_METADATA_PREFIX_LOWER}{name}")
}

impl Job {
    /// Resolves the metadata of the destination: what is stored where the destination goes, the metadata and tags, the object
    /// lock, the replication markers, the compression entries; refuses a copy that changes nothing.
    pub(crate) async fn state(&mut self, lock: &Lock) -> S3Result<()> {
        let info = info_fn(&self.w, lock);
        let stored = self.stored_info(&info).await?;
        let stored_lock = stored_object_lock_state(&stored.user_defined);
        self.metadata_and_tags(&stored).await?;
        self.apply_object_lock(&info, stored_lock).await?;
        self.apply_replication().await;
        self.apply_compression();
        self.finish_checks()
    }

    /// A trusted replica rewrites a version that may exist: what it stores is ordered against the stored state.
    async fn stored_info(&self, info: &GetObjectInfoFn) -> S3Result<ObjectInfo> {
        if !self.w.trust.replica {
            return Ok(ObjectInfo::default());
        }
        let (ctx, version) = (&self.w.cx.ctx, &self.dst_opts.version_id);
        replica_stored_object_info(ctx, info, &self.w.bucket, &self.w.key, version).await.map_err(|error| self.w.fail(&error))
    }

    async fn metadata_and_tags(&mut self, stored: &ObjectInfo) -> S3Result<()> {
        let local_stamp = if self.same { stored_stamp(&self.info) } else { String::new() };
        self.info.user_defined = destination_metadata(&self.w, &self.info.user_defined)?;
        let tags = destination_tags(&self.w, &self.info.user_tags)?;
        let stored_stamp = stored_stamp(stored);
        let state = TagState {
            tags: &tags,
            stored_tags: &stored.user_tags,
            stored_stamp: &stored_stamp,
            local_stamp: &local_stamp,
            source_stamp: self.dst_opts.replication_source_tagging_timestamp.clone(),
        };
        stamp_tags(&mut self.info.user_defined, self.dst_opts.replication_request, &state);
        self.authorize_final_tags().await?;
        // an SSE-C rotation snapshot of the reserved keys must not bring the old stamp back over the accepted state
        self.enc_meta.remove(&stamp_key(TAGGING_TIMESTAMP));
        self.clean_reserved();
        Ok(())
    }

    /// Copied tags that ended up different from the source's are tags the caller writes: they must be allowed.
    async fn authorize_final_tags(&self) -> S3Result<()> {
        if tag_replace(&self.w.head.headers) {
            return Ok(());
        }
        let tags = self.info.user_defined.get(s3lite_services::internal::http::AMZ_OBJECT_TAGGING).cloned().unwrap_or_default();
        if tags == self.info.user_tags {
            return Ok(());
        }
        verdict(authorize_tags(&self.w, &tags).await)
    }

    /// Replication status and the lock state of the source never travel with a copy; only the addressed destination and the
    /// incoming update may order a replica.
    fn clean_reserved(&mut self) {
        let metadata = filter_replication_status_metadata(&self.info.user_defined).into_owned();
        let mut metadata = objectlock::filter_object_lock_metadata(&metadata, true, true);
        metadata.remove(&stamp_key(OBJECT_LOCK_RETENTION_TIMESTAMP));
        metadata.remove(&stamp_key(OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP));
        self.info.user_defined = metadata;
    }

    async fn apply_object_lock(&mut self, info: &GetObjectInfoFn, stored_lock: s3lite_services::cmd::ObjectLockState) -> S3Result<()> {
        let replica = self.w.trust.replica;
        let lock = put_lock::check(&self.w, info, replica).await?;
        let source = (self.dst_opts.replication_source_retention_timestamp.clone(), self.dst_opts.replication_source_legalhold_timestamp.clone());
        put_lock::apply(&mut self.info.user_defined, stored_lock, replica, lock, source);
        self.dst_opts.replica_lock_reconcile = replica && !self.dst_opts.version_id.is_empty();
        if replica {
            self.sync_enc_meta_stamps();
        }
        Ok(())
    }

    /// A trusted replica's decision is authoritative: the encryption snapshot agrees with it.
    fn sync_enc_meta_stamps(&mut self) {
        for name in [OBJECT_LOCK_RETENTION_TIMESTAMP, OBJECT_LOCK_LEGAL_HOLD_TIMESTAMP] {
            let key = stamp_key(name);
            match self.info.user_defined.get(&key) {
                Some(value) => self.enc_meta.insert(key, value.clone()),
                None => self.enc_meta.remove(&key),
            };
        }
    }

    async fn apply_replication(&mut self) {
        if self.w.trust.replica {
            replica_markers(&mut self.info.user_defined);
        }
        let op = if self.info.metadata_only { replication::METADATA_REPLICATION_TYPE } else { replication::OBJECT_REPLICATION_TYPE };
        let mopts = self.info.get_must_replicate_options(op, &self.dst_opts);
        put_lock::stamp_replication(&self.w, &mut self.info.user_defined, mopts).await;
    }

    /// The compression entries describe the bytes that are stored: the new ones when the data is rewritten, the source's
    /// when only the metadata changes; the encryption metadata is merged in and nothing sensitive is stored.
    fn apply_compression(&mut self) {
        let metadata_only = self.info.metadata_only && !self.info.legacy && !self.dst_opts.want_server_side_checksum_type.is_set();
        let rewrites = s3lite_services::cmd::copy_rewrites_object_data(metadata_only, &self.copy_src_opts(), &self.dst_opts);
        let prefix = RESERVED_METADATA_PREFIX;
        if rewrites && self.compress {
            let algorithm = s3lite_types::reloc::misc::COMPRESSION_ALGORITHM_V2.to_string();
            self.info.user_defined.insert(format!("{prefix}compression"), algorithm);
            self.info.user_defined.insert(format!("{prefix}actual-size"), self.actual.to_string());
        } else if rewrites {
            self.info.user_defined.remove(&format!("{prefix}compression"));
            self.info.user_defined.remove(&format!("{prefix}actual-size"));
        } else {
            self.info.user_defined.extend(self.source_compression.clone());
        }
        self.info.user_defined.extend(self.enc_meta.clone());
        crypto::remove_sensitive_entries(&mut self.info.user_defined);
    }

    /// A copy onto itself needs REPLACE (of the metadata or the tags) or a new encryption key; a legacy source and a requested
    /// server-side checksum rewrite the data.
    fn finish_checks(&mut self) -> S3Result<()> {
        if self.info.legacy {
            self.info.metadata_only = false;
        }
        let headers = &self.w.head.headers;
        let changes = meta_replace(headers) || tag_replace(headers) || crypto::requested(headers) || crypto::is_source_encrypted(&self.info.user_defined);
        if !changes && self.info.metadata_only && self.src_opts.version_id.is_empty() {
            return Err(from_code(ERR_INVALID_COPY_DEST));
        }
        if self.dst_opts.want_server_side_checksum_type.is_set() {
            self.info.metadata_only = false;
        }
        Ok(())
    }

    /// The sweeper that removes the tiered copy of the version this copy replaces.
    pub(crate) async fn sweeper(&self, lock: &Lock) -> ObjSweeper {
        let mut sweeper = new_obj_sweeper(&self.w.bucket, &self.w.key);
        sweeper.with_versioning(self.dst_opts.versioned, self.dst_opts.version_suspended);
        if !self.info.metadata_only && !self.w.state.tiers.tier_config_mgr.empty() {
            let (info, ctx) = (info_fn(&self.w, lock), self.w.cx.ctx.clone());
            let found = info(ctx, self.w.bucket.clone(), self.w.key.clone(), sweeper.get_opts()).await;
            found.into_iter().for_each(|goi| sweeper.set_transition_state(goi.transitioned_object.clone()));
        }
        sweeper
    }
}
