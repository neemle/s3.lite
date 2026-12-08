use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::StagedReplica;
use crate::prelude::Arc;
use crate::reconcile_stored_object_tags;
use s3lite_ctx::Ctx;
use crate::erasure_object::info_version::{delete_marker_error, er_get_object_info_fn, object_metadata_quorums, read_all_xl};
use crate::erasure_object::metadata_stamp::MetadataStamp;
use crate::erasure_object::source_metadata::SourceMetadata;
use crate::erasure_object::dangling_evidence::DanglingEvidence;

// A metadata only copy of one object version, holding the request while the steps run.
pub(super) struct MetadataCopy<'a> {
    pub(super) objects: &'a ErasureObjects,
    pub(super) spec: CopySpec<'a>,
}

impl MetadataCopy<'_> {
pub(super) async fn run(mut self) -> Result<ObjectInfo> {
        let mut source = self.read_source().await?;
        self.reconcile_replica_lock(&source.file_info).await?;
        filter_online_disks_inplace(&source.file_info, &source.meta_arr, &mut source.online_disks);
        let version_id = self.destination_version_id(&mut source.file_info);
        self.verify_replica_content(&source, &version_id).await?;
        self.verify_overwrite_allowed(&version_id).await?;
        self.write_metadata(source, &version_id).await
    }

fn source_error(&self, error: Error) -> Error {
        to_object_err(error, &[self.spec.src_bucket, self.spec.src_object])
    }

// Read metadata associated with the object from all disks.
    async fn read_source_metadata(&self, disks: &Vec<Option<Arc<dyn StorageAPI>>>) -> (Vec<FileInfo>, Vec<Option<Error>>) {
        let spec = &self.spec;
        if spec.src_opts.version_id.is_empty() {
            return read_all_xl(disks, spec.src_bucket, spec.src_object, true, false).await;
        }
        read_all_file_info(&GLOBAL_CONTEXT, disks, &VersionSource { origbucket: "", bucket: spec.src_bucket, object: spec.src_object, version_id: &spec.src_opts.version_id, read_data: true, healing: false }).await
    }

async fn read_source(&self) -> Result<SourceMetadata> {
        let spec = &self.spec;
        let storage_disks = self.objects.get_disks();
        let (meta_arr, mut errs) = self.read_source_metadata(&storage_disks).await;
        let (read_quorum, write_quorum) = match object_metadata_quorums(&meta_arr, &mut errs, self.objects.default_parity_count as i64) {
            Ok(quorums) => quorums,
            Err(error) => {
                let evidence = DanglingEvidence { meta_arr: &meta_arr, errs: &errs, data_errs_by_part: None };
                let error = self.objects.resolve_dangling(error, ObjectRef::new(spec.src_bucket, spec.src_object), evidence, &spec.src_opts).await;
                return Err(self.source_error(error));
            }
        };
        // List all online disks and pick the latest valid metadata.
        let (online_disks, mod_time, etag) = list_online_disks(&storage_disks, &meta_arr, &errs, read_quorum);
        let file_info = pick_valid_file_info(&GLOBAL_CONTEXT, &meta_arr, mod_time, &etag, read_quorum).map_err(|error| self.source_error(error))?;
        if file_info.deleted {
            return Err(delete_marker_error(spec.src_bucket, spec.src_object, spec.src_opts.version_id.is_empty()));
        }
        Ok(SourceMetadata { meta_arr, online_disks, file_info, write_quorum })
    }

// The stored object info that the replicated lock state is reconciled with.
    async fn stored_replica_info(&self) -> Result<ObjectInfo> {
        let dst_opts = &self.spec.dst_opts;
        // The info describes the source of the new reference, not the version being replaced.
        // A pooled lookup also preserves protection merged from another copy, even when this
        // set holds a newer weak revision.
        let get_info = dst_opts.replica_object_info.clone().unwrap_or_else(|| er_get_object_info_fn(self.objects));
        let unlocked: GetObjectInfoFn = Arc::new(move |ctx: Ctx, bucket: String, object: String, mut options: ObjectOptions| {
            options.no_lock = true;
            get_info(ctx, bucket, object, options)
        });
        replica_stored_object_info(&GLOBAL_CONTEXT, &unlocked, self.spec.dst_bucket, self.spec.dst_object, &dst_opts.version_id).await
    }

async fn reconcile_replica_lock(&mut self, file_info: &FileInfo) -> Result<()> {
        let spec = &self.spec;
        if !spec.dst_opts.replica_lock_reconcile {
            return Ok(());
        }
        let stored = if spec.src_info.version_only || spec.dst_opts.replica_object_info.is_some() {
            self.stored_replica_info().await?
        } else {
            file_info.to_object_info(&HostDecrypter(self.objects.deps.host), spec.dst_bucket, spec.dst_object, spec.dst_opts.versioned || spec.dst_opts.version_suspended)
        };
        let tagging_timestamp = stored.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}")).cloned().unwrap_or_default();
        let user_defined = &mut self.spec.src_info.user_defined;
        reconcile_stored_object_lock(user_defined, stored_object_lock_state(&stored.user_defined));
        reconcile_stored_object_tags(user_defined, &stored.user_tags, tagging_timestamp);
        Ok(())
    }

fn destination_version_id(&self, file_info: &mut FileInfo) -> String {
        let spec = &self.spec;
        if !spec.src_info.version_only {
            return spec.src_info.version_id.clone();
        }
        // preserve destination versionId if specified.
        if !spec.dst_opts.version_id.is_empty() {
            return spec.dst_opts.version_id.clone();
        }
        file_info.is_latest = true; // we are creating a new version so this is latest.
        must_get_uuid()
    }

async fn verify_replica_content(&self, source: &SourceMetadata, version_id: &str) -> Result<()> {
        let spec = &self.spec;
        let dst_opts = &spec.dst_opts;
        if !(spec.src_info.version_only && (dst_opts.replica_lock_reconcile || dst_opts.replication_request) && !dst_opts.data_movement) {
            return Ok(());
        }
        let mut candidate = source.meta_arr.clone();
        for file_info in &mut candidate {
            file_info.version_id = version_id.to_string();
            file_info.metadata = spec.src_info.user_defined.clone();
        }
        let (read_disks, read_meta) = shuffle_disks_and_parts_metadata_by_index(&source.online_disks, &candidate, &source.file_info);
        self.objects.check_replica_content(&StagedReplica { bucket: spec.dst_bucket, object: spec.dst_object, stage_bucket: spec.src_bucket, stage_object: spec.src_object, metadata: &read_meta, disks: &read_disks, options: dst_opts }).await?;
        Ok(())
    }

async fn verify_overwrite_allowed(&self, version_id: &str) -> Result<()> {
        let spec = &self.spec;
        let dst_opts = &spec.dst_opts;
        let overwrites_null_version = version_id.is_empty() || version_id == NULL_VERSION_ID;
        if dst_opts.replication_request || dst_opts.replica_lock_reconcile || dst_opts.data_movement || !overwrites_null_version {
            return Ok(());
        }
        let get_object_info = dst_opts.replica_object_info.clone().unwrap_or_else(|| er_get_object_info_fn(self.objects));
        check_object_locked_for_overwrite(self.objects.deps.object_lock(), &GLOBAL_CONTEXT, (self.objects.sys(), spec.dst_bucket, spec.dst_object), &get_object_info)
            .await
            .map_err(|error| to_object_err(error, &[spec.dst_bucket, spec.dst_object]))?;
        Ok(())
    }

// Update `xl.meta` content on each disk, with a unique `xl.meta` for each disk.
    async fn write_metadata(&mut self, mut source: SourceMetadata, version_id: &str) -> Result<ObjectInfo> {
        let spec = &mut self.spec;
        // We only preserve modTime if dstOpts.MTime is true; in all other cases mtime is latest.
        let mod_time = if spec.dst_opts.m_time.is_zero() { self.objects.deps.clock.now() } else { spec.dst_opts.m_time };
        // The reference aliases the two maps, so the ETag set on the source is part of the object info that
        // is returned.
        let etag = spec.src_info.e_tag.clone();
        spec.src_info.user_defined.insert("etag".to_string(), etag);
        let stamp = MetadataStamp::new(&mut source.file_info, mod_time, version_id, &spec.src_info.user_defined);
        for file_info in source.meta_arr.iter_mut().filter(|file_info| file_info.is_valid()) {
            stamp.apply(file_info);
        }
        let (_, error) = write_unique_file_info(&GLOBAL_CONTEXT, &source.online_disks, MetaTarget { origbucket: "", bucket: spec.src_bucket, prefix: spec.src_object, quorum: source.write_quorum }, &source.meta_arr).await;
        if let Some(error) = error {
            return Err(to_object_err(error, &[spec.src_bucket, spec.src_object]));
        }
        Ok(source.file_info.to_object_info(&HostDecrypter(self.objects.deps.host), spec.src_bucket, spec.src_object, spec.src_opts.versioned || spec.src_opts.version_suspended))
    }
}
