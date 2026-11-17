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
    authorizeRequestWithTagsWith, filterReplicationStatusMetadata, newObjSweeper, objSweeper,
    replicaStoredObjectInfo, storedObjectLockState, withScopedReqObject, AuthCtx, ObjectInfoMustReplicate, TagCtx,
};
use s3lite_services::internal::bucket::object::lock as objectlock;
use s3lite_services::internal::crypto;
use s3lite_services::internal::bucket::replication;
use s3lite_services::pkg::policy;
use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::api_errors::{APIErrorCode, ErrInvalidCopyDest};
use s3lite_types::reloc::replication::{ObjectLockLegalHoldTimestamp, ObjectLockRetentionTimestamp, TaggingTimestamp};
use s3lite_types::reloc::reserved::{ReservedMetadataPrefix, ReservedMetadataPrefixLower};
use s3s::S3Result;
use std::sync::Arc;

/// PutObject on the destination with the given tags as the request tags of the policy.
pub(crate) async fn authorize_tags(w: &Write, tags: &str) -> APIErrorCode {
    let auth = AuthCtx::of(w.state);
    withScopedReqObject(&w.cx.ctx, &w.bucket, &w.key, "", || {
        authorizeRequestWithTagsWith(&auth, &w.cx.ctx, &w.shim, policy::PutObjectAction, TagCtx { existing: "", request: Some(tags) })
    })
    .await
}

/// `GetObjectInfo` under the locks the copy holds (the lock is not taken again).
fn info_fn(w: &Write, lock: &Lock) -> GetObjectInfoFn {
    let (objects, ctx) = (w.cx.objects.clone(), lock.ctx.clone());
    Arc::new(move |_ctx, bucket, object, mut opts| {
        let (objects, ctx) = (objects.clone(), ctx.clone());
        Box::pin(async move {
            opts.NoLock = true;
            objects.GetObjectInfo(&ctx, &bucket, &object, opts).await
        })
    })
}

fn stamp_key(name: &str) -> String {
    format!("{ReservedMetadataPrefixLower}{name}")
}

impl Job {
    /// Resolves the metadata of the destination: what is stored where the destination goes, the metadata and tags, the object
    /// lock, the replication markers, the compression entries; refuses a copy that changes nothing.
    pub(crate) async fn state(&mut self, lock: &Lock) -> S3Result<()> {
        let info = info_fn(&self.w, lock);
        let stored = self.stored_info(&info).await?;
        let stored_lock = storedObjectLockState(&stored.UserDefined);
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
        let (ctx, version) = (&self.w.cx.ctx, &self.dst_opts.VersionID);
        replicaStoredObjectInfo(ctx, info, &self.w.bucket, &self.w.key, version).await.map_err(|e| self.w.fail(&e))
    }

    async fn metadata_and_tags(&mut self, stored: &ObjectInfo) -> S3Result<()> {
        let local_stamp = if self.same { stored_stamp(&self.info) } else { String::new() };
        self.info.UserDefined = destination_metadata(&self.w, &self.info.UserDefined)?;
        let tags = destination_tags(&self.w, &self.info.UserTags)?;
        let stored_stamp = stored_stamp(stored);
        let state = TagState {
            tags: &tags,
            stored_tags: &stored.UserTags,
            stored_stamp: &stored_stamp,
            local_stamp: &local_stamp,
            source_stamp: self.dst_opts.ReplicationSourceTaggingTimestamp.clone(),
        };
        stamp_tags(&mut self.info.UserDefined, self.dst_opts.ReplicationRequest, &state);
        self.authorize_final_tags().await?;
        // an SSE-C rotation snapshot of the reserved keys must not bring the old stamp back over the accepted state
        self.enc_meta.remove(&stamp_key(TaggingTimestamp));
        self.clean_reserved();
        Ok(())
    }

    /// Copied tags that ended up different from the source's are tags the caller writes: they must be allowed.
    async fn authorize_final_tags(&self) -> S3Result<()> {
        if tag_replace(&self.w.shim.Header) {
            return Ok(());
        }
        let tags = self.info.UserDefined.get(s3lite_services::internal::http::AmzObjectTagging).cloned().unwrap_or_default();
        if tags == self.info.UserTags {
            return Ok(());
        }
        verdict(authorize_tags(&self.w, &tags).await)
    }

    /// Replication status and the lock state of the source never travel with a copy; only the addressed destination and the
    /// incoming update may order a replica.
    fn clean_reserved(&mut self) {
        let metadata = filterReplicationStatusMetadata(&self.info.UserDefined).into_owned();
        let mut metadata = objectlock::FilterObjectLockMetadata(&metadata, true, true);
        metadata.remove(&stamp_key(ObjectLockRetentionTimestamp));
        metadata.remove(&stamp_key(ObjectLockLegalHoldTimestamp));
        self.info.UserDefined = metadata;
    }

    async fn apply_object_lock(&mut self, info: &GetObjectInfoFn, stored_lock: s3lite_services::cmd::objectLockState) -> S3Result<()> {
        let replica = self.w.trust.replica;
        let lock = put_lock::check(&self.w, info, replica).await?;
        let source = (self.dst_opts.ReplicationSourceRetentionTimestamp.clone(), self.dst_opts.ReplicationSourceLegalholdTimestamp.clone());
        put_lock::apply(&mut self.info.UserDefined, stored_lock, replica, lock, source);
        self.dst_opts.ReplicaLockReconcile = replica && !self.dst_opts.VersionID.is_empty();
        if replica {
            self.sync_enc_meta_stamps();
        }
        Ok(())
    }

    /// A trusted replica's decision is authoritative: the encryption snapshot agrees with it.
    fn sync_enc_meta_stamps(&mut self) {
        for name in [ObjectLockRetentionTimestamp, ObjectLockLegalHoldTimestamp] {
            let key = stamp_key(name);
            match self.info.UserDefined.get(&key) {
                Some(v) => self.enc_meta.insert(key, v.clone()),
                None => self.enc_meta.remove(&key),
            };
        }
    }

    async fn apply_replication(&mut self) {
        if self.w.trust.replica {
            replica_markers(&mut self.info.UserDefined);
        }
        let op = if self.info.metadataOnly { replication::MetadataReplicationType } else { replication::ObjectReplicationType };
        let mopts = self.info.getMustReplicateOptions(op, &self.dst_opts);
        put_lock::stamp_replication(&self.w, &mut self.info.UserDefined, mopts).await;
    }

    /// The compression entries describe the bytes that are stored: the new ones when the data is rewritten, the source's
    /// when only the metadata changes; the encryption metadata is merged in and nothing sensitive is stored.
    fn apply_compression(&mut self) {
        let metadata_only = self.info.metadataOnly && !self.info.Legacy && !self.dst_opts.WantServerSideChecksumType.IsSet();
        let rewrites = s3lite_services::cmd::copyRewritesObjectData(metadata_only, &self.copy_src_opts(), &self.dst_opts);
        let prefix = ReservedMetadataPrefix;
        if rewrites && self.compress {
            let algorithm = s3lite_types::reloc::misc::compressionAlgorithmV2.to_string();
            self.info.UserDefined.insert(format!("{prefix}compression"), algorithm);
            self.info.UserDefined.insert(format!("{prefix}actual-size"), self.actual.to_string());
        } else if rewrites {
            self.info.UserDefined.remove(&format!("{prefix}compression"));
            self.info.UserDefined.remove(&format!("{prefix}actual-size"));
        } else {
            self.info.UserDefined.extend(self.source_compression.clone());
        }
        self.info.UserDefined.extend(self.enc_meta.clone());
        crypto::RemoveSensitiveEntries(&mut self.info.UserDefined);
    }

    /// A copy onto itself needs REPLACE (of the metadata or the tags) or a new encryption key; a legacy source and a requested
    /// server-side checksum rewrite the data.
    fn finish_checks(&mut self) -> S3Result<()> {
        if self.info.Legacy {
            self.info.metadataOnly = false;
        }
        let h = &self.w.shim.Header;
        let changes = meta_replace(h) || tag_replace(h) || crypto::Requested(&h.to_header_map()) || crypto::IsSourceEncrypted(&self.info.UserDefined);
        if !changes && self.info.metadataOnly && self.src_opts.VersionID.is_empty() {
            return Err(from_code(ErrInvalidCopyDest));
        }
        if self.dst_opts.WantServerSideChecksumType.IsSet() {
            self.info.metadataOnly = false;
        }
        Ok(())
    }

    /// The sweeper that removes the tiered copy of the version this copy replaces.
    pub(crate) async fn sweeper(&self, lock: &Lock) -> objSweeper {
        let mut sweeper = newObjSweeper(&self.w.bucket, &self.w.key);
        sweeper.WithVersioning(self.dst_opts.Versioned, self.dst_opts.VersionSuspended);
        if !self.info.metadataOnly && !self.w.state.tiers.tier_config_mgr.Empty() {
            let (info, ctx) = (info_fn(&self.w, lock), self.w.cx.ctx.clone());
            if let Ok(goi) = info(ctx, self.w.bucket.clone(), self.w.key.clone(), sweeper.GetOpts()).await {
                sweeper.SetTransitionState(goi.TransitionedObject.clone());
            }
        }
        sweeper
    }
}
