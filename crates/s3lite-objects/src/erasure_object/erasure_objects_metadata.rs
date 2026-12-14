use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::monotonic_metadata_timestamp;
use crate::prelude::Arc;
use crate::internal::http as xhttp;
use futures::FutureExt;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::s3_client::pkg::tags;
use crate::erasure_object::info_version::{count_online_disks, object_metadata_quorums, read_all_xl, should_check_for_dangling};
use crate::erasure_object::delete_version::absent_error;
use crate::erasure_object::dangling_evidence::DanglingEvidence;
use crate::erasure_object::disk_set::DiskSet;
use crate::erasure_object::transition::Transition;

impl ErasureObjects {
// Send the successful but partial upload/delete, however ignore
    // if the channel is blocked by other items.
    pub fn add_partial(&self, bucket: &str, object: &str, version_id: &str) {
        self.deps.heal.add_partial_op(PartialOperation {
            bucket: bucket.to_string(),
            object: object.to_string(),
            version_id: version_id.to_string(),
            queued: self.deps.clock.now(),
            ..Default::default()
        });
    }

// Whether a drive is offline or becomes offline during the operation, send it to the MRF list.
    pub fn add_partial_if_offline(&self, bucket: &str, object: &str, version_id: &str, disks: &DiskSet) {
        if count_online_disks(disks) < disks.len() {
            self.add_partial(bucket, object, version_id);
        }
    }

// Reads the metadata of the object from all drives; returns the latest valid one the quorum agrees on and the drives holding it.
    pub(super) async fn read_quorum_file_info(&self, object: ObjectRef<'_>, options: &ObjectOptions) -> Result<(FileInfo, DiskSet)> {
        let ObjectRef { bucket, object } = object;
        let disks = self.get_disks();
        let (meta_arr, mut errs) = if options.version_id.is_empty() {
            read_all_xl(&disks, bucket, object, false, false).await
        } else {
            read_all_file_info(&GLOBAL_CONTEXT, &disks, &VersionSource { origbucket: "", bucket, object, version_id: &options.version_id, read_data: false, healing: false }).await
        };
        let read_quorum = match object_metadata_quorums(&meta_arr, &mut errs, self.default_parity_count as i64) {
            Ok((read_quorum, _)) => read_quorum,
            Err(error) => {
                let dangling = should_check_for_dangling(&error, &errs, bucket, self.sys()) && self.delete_if_dangling(bucket, object, DanglingEvidence { meta_arr: &meta_arr, errs: &errs, data_errs_by_part: None }, options).await.is_ok();
                return Err(to_object_err(if dangling { absent_error(&options.version_id) } else { error }, &[bucket, object]));
            }
        };
        // List all online disks.
        let (mut online_disks, mod_time, etag) = list_online_disks(&disks, &meta_arr, &errs, read_quorum);
        // Pick latest valid metadata.
        let file_info = pick_valid_file_info(&GLOBAL_CONTEXT, &meta_arr, mod_time, &etag, read_quorum).map_err(|error| to_object_err(error, &[bucket, object]))?;
        filter_online_disks_inplace(&file_info, &meta_arr, &mut online_disks);
        Ok((file_info, online_disks))
    }

pub async fn put_object_metadata(&self, bucket: &str, object: &str, mut options: ObjectOptions) -> Result<ObjectInfo> {
        // Lock the object before updating metadata.
        let no_lock = options.no_lock;
        self.with_object_write_lock(ObjectRef::new(bucket, object), no_lock, &self.deps.operation_timeout, self.update_metadata_locked(bucket, object, &mut options)).await
    }

pub(super) async fn update_metadata_locked(&self, bucket: &str, object: &str, options: &mut ObjectOptions) -> Result<ObjectInfo> {
        let (mut file_info, online_disks) = self.read_quorum_file_info(ObjectRef::new(bucket, object), options).await?;
        if file_info.deleted {
            return Err(to_object_err(anyhow::Error::new(RequestError::MethodNotAllowed), &[bucket, object]));
        }
        // if version-id is not specified retention is supposed to be set on the latest object.
        if options.version_id.is_empty() {
            options.version_id = file_info.version_id.clone();
        }
        let versioning = options.versioned || options.version_suspended;
        let mut object_info = file_info.to_object_info(&HostDecrypter(self.deps.host), bucket, object, versioning);
        if let Some(eval_fn) = &options.eval_metadata_fn {
            let (updated, _, eval_error) = eval_fn(std::mem::take(&mut object_info), None).await;
            object_info = updated;
            if let Some(error) = eval_error {
                return Err(error);
            }
        }
        file_info.metadata.extend(object_info.user_defined);
        file_info.mod_time = options.m_time;
        file_info.version_id = options.version_id.clone();
        self.update_object_meta(bucket, object, &file_info, &online_disks).await.map_err(|error| to_object_err(error, &[bucket, object]))?;
        Ok(file_info.to_object_info(&HostDecrypter(self.deps.host), bucket, object, versioning))
    }

// PutObjectTags - replace or add tags to an existing object
    pub async fn put_object_tags(&self, bucket: &str, object: &str, tags: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        // Lock the object before updating tags.
        self.with_object_write_lock(ObjectRef::new(bucket, object), options.no_lock, &self.deps.operation_timeout, self.update_tags_locked(bucket, object, tags, &options)).await
    }

pub(super) async fn update_tags_locked(&self, bucket: &str, object: &str, tags: &str, options: &ObjectOptions) -> Result<ObjectInfo> {
        let (mut file_info, online_disks) = self.read_quorum_file_info(ObjectRef::new(bucket, object), options).await?;
        if file_info.deleted {
            let error = if options.version_id.is_empty() { anyhow::Error::new(StorageError::FileNotFound) } else { anyhow::Error::new(RequestError::MethodNotAllowed) };
            return Err(to_object_err(error, &[bucket, object]));
        }
        file_info.metadata.insert(xhttp::AMZ_OBJECT_TAGGING.to_string(), tags.to_string());
        file_info.replication_state = options.put_replication_state();
        let timestamp_key = format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}");
        let incoming = options.user_defined.get(&timestamp_key).cloned().unwrap_or_default();
        let stored = file_info.metadata.get(&timestamp_key).cloned().unwrap_or_default();
        let stamp = monotonic_metadata_timestamp(&incoming, &stored);
        file_info.metadata.extend(options.user_defined.clone());
        if !stamp.is_empty() {
            file_info.metadata.insert(timestamp_key, stamp);
        }
        self.update_object_meta(bucket, object, &file_info, &online_disks).await.map_err(|error| to_object_err(error, &[bucket, object]))?;
        Ok(file_info.to_object_info(&HostDecrypter(self.deps.host), bucket, object, options.versioned || options.version_suspended))
    }

pub async fn update_object_meta_with_opts(&self, object: ObjectRef<'_>, file_info: &FileInfo, online_disks: &Vec<Option<Arc<dyn StorageAPI>>>, options: UpdateMetadataOpts) -> Result<()> {
        if file_info.metadata.is_empty() {
            return Ok(());
        }
        // Start writing `xl.meta` to all disks in parallel.
        let write_quorum = file_info.write_quorum(self.default_w_quorum() as isize) as i64;
        Self::on_all_disks(online_disks, write_quorum, |disk| {
            let (bucket, object, file_info, options) = (object.bucket.to_string(), object.object.to_string(), file_info.clone(), options.clone());
            async move {
                match disk {
                    Some(disk) => disk.update_metadata(&GLOBAL_CONTEXT, StoragePath::new(bucket, object), file_info, options).await,
                    None => Err(anyhow::Error::new(StorageError::DiskNotFound)),
                }
            }.boxed()
        }).await
    }

// updateObjectMeta will update the metadata of a file.
    pub async fn update_object_meta(&self, bucket: &str, object: &str, file_info: &FileInfo, online_disks: &Vec<Option<Arc<dyn StorageAPI>>>) -> Result<()> {
        self.update_object_meta_with_opts(ObjectRef::new(bucket, object), file_info, online_disks, UpdateMetadataOpts::default()).await
    }

// GetObjectTags - get object tags from an existing object
    pub async fn get_object_tags(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<tags::Tags> {
        // GetObjectInfo will return tag value as well
        let object_info = self.get_object_info(bucket, object, options).await?;

        tags::parse_object_tags(&object_info.user_tags)
    }

// TransitionObject - transition object content to target tier.
    pub async fn transition_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<()> {
        let tier_driver = self.deps.tiers.tier_config_mgr.get_driver(&GLOBAL_CONTEXT, &options.transition.tier).await?;
        let transition = Transition { erasure_objects: self, bucket, object, options: &options, tier_driver };
        // Acquire write lock before starting to transition the object.
        self.with_object_write_lock(ObjectRef::new(bucket, object), options.no_lock, &self.deps.delete_operation_timeout, transition.run()).await
    }
}

impl ErasureObjects {
// DecomTieredObject - moves tiered object to another pool during decommissioning.
    pub async fn decom_tiered_object(&self, bucket: &str, object: &str, mut file_info: FileInfo, options: ObjectOptions) -> Result<()> {
        // No metadata is set, allocate a new one. (UserDefined is a plain HashMap; nil check is a no-op)
        // overlay Erasure info for this set of disks
        let storage_disks = self.get_disks();
        // Get parity and data drive count based on storage class metadata
        let mut parity_drives = self.deps.storage_class.snapshot().get_parity_for_sc(&options.user_defined.get(xhttp::AMZ_STORAGE_CLASS).cloned().unwrap_or_default());
        if parity_drives < 0 {
            parity_drives = self.default_parity_count as i32;
        }
        let data_drives = storage_disks.len() as i32 - parity_drives;

        // we now know the number of blocks this object needs for data and parity.
        // writeQuorum is dataBlocks + 1
        let mut write_quorum = data_drives;
        if data_drives == parity_drives {
            write_quorum += 1;
        }

        // Initialize parts metadata
        let mut parts_metadata: Vec<FileInfo> = vec![FileInfo::default(); storage_disks.len()];

        let mut fi2 = new_file_info(&path_join(&[bucket, object]), data_drives as isize, parity_drives as isize);
        self.deps.place_shards(&mut fi2, bucket, object);
        file_info.erasure = fi2.erasure.clone();
        // Initialize erasure metadata.
        for index in 0..parts_metadata.len() {
            parts_metadata[index] = file_info.clone();
            parts_metadata[index].erasure.index = index + 1;
        }

        // Order disks according to erasure distribution
        let (online_disks, pm) = shuffle_disks_and_parts_metadata(&storage_disks, &parts_metadata, &file_info);
        parts_metadata = pm;

        let (_, werr) = write_unique_file_info(&GLOBAL_CONTEXT, &online_disks, MetaTarget { origbucket: "", bucket: bucket, prefix: object, quorum: write_quorum as i64 }, &parts_metadata).await;
        if let Some(error) = werr {
            return Err(to_object_err(error, &[bucket, object]));
        }

        Ok(())
    }
}
