use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::audit_object_erasure_set;
use crate::err_delete_all_unsupported;
use crate::prelude::Arc;
use crate::internal::http as xhttp;
use s3lite_ctx::Ctx;
use futures::FutureExt;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::pkg::sync::errgroup;
use futures::future::BoxFuture;
use crate::erasure_object::info_version::g14_ignored_targets;
use crate::erasure_object::delete_version::{delete_quorum, delete_tree, is_version_or_object_not_found, stamp_inline_parts};
use crate::erasure_object::metacache_write::MetacacheWrite;
use crate::erasure_object::put_object::PutObject;
use crate::erasure_object::disks::Disks;
use crate::erasure_object::version_deletion::VersionDeletion;
use crate::erasure_object::bulk_deletion::BulkDeletion;
use crate::erasure_object::object_deletion::ObjectDeletion;

impl ErasureObjects {
// The number of data and parity drives of a metacache object, by its storage class.
    pub(super) fn metacache_drive_split(&self, options: &ObjectOptions, drive_count: usize) -> (isize, isize) {
        let storage_class = options.user_defined.get(xhttp::AMZ_STORAGE_CLASS).cloned().unwrap_or_default();
        let parity_drives = self.deps.storage_class.snapshot().get_parity_for_sc(&storage_class) as isize;
        let parity_drives = if parity_drives < 0 { self.default_parity_count as isize } else { parity_drives };
        (drive_count as isize - parity_drives, parity_drives)
    }

pub async fn put_metacache_object(&self, key: &str, reader: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        // Get parity and data drive count based on storage class metadata
        let storage_disks = self.get_disks();
        let (data_drives, parity_drives) = self.metacache_drive_split(&options, storage_disks.len());

        // Validate input data size and it can never be less than zero.
        if reader.reader.size() < -1 {
            bug_log_if(&GLOBAL_CONTEXT, anyhow::Error::new(RequestError::InvalidArgument), &[]);
            return Err(to_object_err(anyhow::Error::new(RequestError::InvalidArgument), &[]));
        }

        let mut file_info = new_file_info(&path_join(&[self.sys().meta(), key]), data_drives, parity_drives);
        file_info.data_dir = must_get_uuid();

        // Initialize erasure metadata and order disks according to erasure distribution
        let parts_metadata = vec![file_info.clone(); storage_disks.len()];
        let (mut online_disks, mut parts_metadata) = shuffle_disks_and_parts_metadata(&storage_disks, &parts_metadata, &file_info);

        // we now know the number of blocks this object needs for data and parity.
        // writeQuorum is dataBlocks + 1
        let write_quorum = (data_drives + isize::from(data_drives == parity_drives)) as i64;
        let erasure = self.pooled_erasure(&file_info).map_err(|error| to_object_err(error, &[self.sys().meta(), key]))?;
        let write = MetacacheWrite { objects: self, key, erasure, block_size: file_info.erasure.block_size, write_quorum };
        let encoding = write.encode(&GLOBAL_CONTEXT, reader, &online_disks).await?;
        let index = options.index_cb.as_ref().map(|callback| callback()).unwrap_or_default();

        let mod_time = self.deps.clock.now();
        let actual_size = reader.reader.actual_size();
        for ((disk, metadata), shard) in online_disks.iter_mut().zip(parts_metadata.iter_mut()).zip(encoding.shards) {
            match shard {
                // Make sure to avoid writing to disks which we couldn't complete in erasure.Encode()
                None => *disk = None,
                Some(shard) => {
                    metadata.data = Some(shard);
                    metadata.add_object_part_info(ObjectPartInfo { number: 1, size: encoding.size, actual_size, mod_time, index: index.clone(), ..Default::default() });
                }
            }
        }

        stamp_inline_parts(&mut parts_metadata, encoding.size, mod_time, &options.user_defined);

        write.commit(&online_disks, &parts_metadata, file_info, &options).await
    }

// PutObject - creates an object upon reading from the input stream
    // until EOF, erasure codes the data across all disk and additionally
    // writes `xl.meta` which carries the necessary metadata for future
    // object operations.
    pub async fn put_object(&self, bucket: &str, object: &str, data: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        self.perform_put_object(bucket, object, data, options).await
    }
}

impl ErasureObjects {
// The reader of object info bound to this erasure set.
    pub(super) fn local_object_info_fn(&self) -> GetObjectInfoFn {
        let erasure_objects = self.clone();
        Arc::new(move |_ctx: Ctx, bucket: String, object: String, options: ObjectOptions| {
            let erasure_objects = erasure_objects.clone();
            async move { erasure_objects.read_object_info(&bucket, &object, &options).await }.boxed()
        })
    }

// Runs `body` under the exclusive namespace lock of the object, unless `no_lock` says the caller holds it already.
    pub async fn with_object_write_lock<T>(&self, object: ObjectRef<'_>, no_lock: bool, timeout: &DynamicTimeout, body: impl Future<Output = Result<T>>) -> Result<T> {
        if no_lock {
            return body.await;
        }
        let lock = self.new_ns_lock(object.bucket, object.object);
        let lock_context = lock.get_lock(&GLOBAL_CONTEXT, timeout).await?;
        let result = body.await;
        lock.unlock_exclusive(lock_context);
        result
    }

// putObject wrapper for erasureObjects PutObject
    pub async fn perform_put_object(&self, bucket: &str, object: &str, reader: &mut PutObjReader, options: ObjectOptions) -> Result<ObjectInfo> {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "PutObject", object, self);
        }
        let mut put = PutObject { erasure_objects: self, bucket, object, options, precondition_lock: None, temp_object: None };
        let result = put.run(reader).await;
        put.clean_up().await;
        result
    }
}

impl ErasureObjects {
// Runs `action` on every disk in parallel and succeeds when `write_quorum` of them did.
    pub async fn on_all_disks<Action>(disks: &Disks, write_quorum: i64, action: Action) -> Result<()>
    where
        Action: Fn(Option<Arc<dyn StorageAPI>>) -> BoxFuture<'static, Result<()>>,
    {
        let group = errgroup::with_n_errs(disks.len());
        for (index, disk) in disks.iter().enumerate() {
            group.spawn(action(disk.clone()), index);
        }
        let mut errors = group.wait().await;
        // return errors if any during deletion
        match reduce_write_quorum_errs(&GLOBAL_CONTEXT, &mut errors, &g14_ignored_targets(), write_quorum) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

pub async fn delete_object_version(&self, object: ObjectRef<'_>, file_info: &FileInfo, force_del_marker: bool, purge: bool) -> Result<()> {
        let disks = self.get_disks();
        let deletion = VersionDeletion { bucket: object.bucket.to_string(), object: object.object.to_string(), file_info: file_info.clone(), force_del_marker, purge };
        Self::on_all_disks(&disks, delete_quorum(&disks), |disk| deletion.clone().apply(disk).boxed()).await
    }

// DeleteObjects deletes objects/versions in bulk, this function will still automatically split objects list
    // into smaller bulks if some object names are found to be duplicated in the delete list, splitting
    // into smaller bulks will avoid holding twice the write lock of the duplicated object names.
    pub async fn delete_objects(&self, bucket: &str, objects: &Vec<ObjectToDelete>, options: ObjectOptions) -> (Vec<DeletedObject>, Vec<Option<Error>>) {
        if options.delete_all_versions {
            return (vec![DeletedObject::default(); objects.len()], objects.iter().map(|_| Some(err_delete_all_unsupported())).collect());
        }
        if !options.no_audit_log {
            for object in objects.iter() {
                audit_object_erasure_set(&GLOBAL_CONTEXT, "DeleteObjects", &object.object_name, self);
            }
        }
        let storage_disks = self.get_disks();
        let mut deletion = BulkDeletion::plan(bucket, objects, &options);
        let disk_results = deletion.delete_on_disks(&storage_disks).await;
        let errors = deletion.reduce(disk_results, delete_quorum(&storage_disks));
        self.queue_failed_deletes(bucket, &deletion.deleted, &errors, &storage_disks);
        (deletion.deleted, errors)
    }

// Check failed deletes across multiple objects
    pub(super) fn queue_failed_deletes(&self, bucket: &str, deleted: &[DeletedObject], errors: &[Option<Error>], disks: &Vec<Option<Arc<dyn StorageAPI>>>) {
        for (object, error) in deleted.iter().zip(errors) {
            // This object errored, we should attempt a heal just in case; all other
            // direct versionId references we should ensure no dangling file is left over.
            if let Some(error) = error
                && !is_version_or_object_not_found(error)
            {
                self.add_partial(bucket, &object.object_name, &object.version_id);
                continue;
            }
            // Check if there is any offline disk and add it to the MRF list
            self.add_partial_if_offline(bucket, &object.object_name, &object.version_id, disks);
        }
    }

pub async fn commit_rename_data_dir(&self, object: ObjectRef<'_>, data_dir: &str, online_disks: &Vec<Option<Arc<dyn StorageAPI>>>, write_quorum: isize) -> Result<()> {
        if data_dir.is_empty() {
            return Ok(());
        }
        let path = path_join(&[object.object, data_dir]);
        Self::on_all_disks(online_disks, write_quorum as i64, |disk| delete_tree(disk, object.bucket.to_string(), path.clone(), false).boxed()).await
    }

pub async fn delete_prefix(&self, bucket: &str, prefix: &str) -> Result<()> {
        let disks = self.get_disks();
        Self::on_all_disks(&disks, delete_quorum(&disks), |disk| delete_tree(disk, bucket.to_string(), prefix.to_string(), true).boxed()).await
    }
}

impl ErasureObjects {
// DeleteObject - deletes an object, this call doesn't necessary reply
    // any error as it is not necessary for the handler to reply back a
    // response to the client request.
    // TODO(port): Go returns objInfo alongside several error paths (e.g. `return goi, LifecycleError::LifecycleNotApplicable`); only the error is returned here.
    pub async fn delete_object(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<ObjectInfo> {
        if options.delete_all_versions {
            return Err(err_delete_all_unsupported());
        }
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "DeleteObject", object, self);
        }
        ObjectDeletion::new(self, bucket, object, options).await?.run().await
    }
}
