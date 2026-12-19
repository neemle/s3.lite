use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::prelude::Arc;
use crate::prelude::HashMap;
use crate::reconcile_stored_object_tags;
use crate::internal::http as xhttp;
use base64::engine::general_purpose::STANDARD as StdEncoding;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure_object::pooled_buffer::PooledBuffer;
use crate::erasure_object::lock_handle::LockHandle;
use crate::erasure_object::drive_layout::DriveLayout;
use crate::erasure_object::staged_object::StagedObject;
use crate::erasure_object::shard_writers::ShardWriters;

// One put of an object into an erasure set: the preconditions, the erasure coded write into the temporary bucket and the commit under the namespace lock.
pub(super) struct PutObject<'a> {
    pub(super) erasure_objects: &'a ErasureObjects,
    pub(super) bucket: &'a str,
    pub(super) object: &'a str,
    pub(super) options: ObjectOptions,
    pub(super) precondition_lock: Option<LockHandle>,
    pub(super) temp_object: Option<String>,
}

impl PutObject<'_> {
pub(super) async fn run(&mut self, reader: &mut PutObjReader) -> Result<ObjectInfo> {
        self.check_preconditions().await?;
        Self::check_size(reader.size())?;
        let mut staged = self.stage(reader).await?;
        self.fill_metadata(&mut staged, reader)?;
        self.commit(staged).await
    }

// Removes the temporary object and releases the lock taken for the preconditions.
    pub(super) async fn clean_up(self) {
        if let Some(temp_object) = &self.temp_object {
            self.erasure_objects.delete_all(self.erasure_objects.sys().tmp(), temp_object).await;
        }
        if let Some((lock, lock_context)) = self.precondition_lock {
            lock.unlock_exclusive(lock_context);
        }
    }

pub(super) fn object_error(&self, error: Error) -> Error {
        to_object_err(error, &[self.bucket, self.object])
    }

pub(super) fn incomplete_body(&self) -> Error {
        IncompleteBody { bucket: self.bucket.to_string(), object: self.object.to_string(), ..Default::default() }.into()
    }

// The reader of the stored object: the replica override when the request carries one.
    pub(super) fn object_info_fn(&self) -> GetObjectInfoFn {
        self.options.replica_object_info.clone().unwrap_or_else(|| self.erasure_objects.local_object_info_fn())
    }

// Validate input data size and it can never be less than -1.
    pub(super) fn check_size(size: i64) -> Result<()> {
        if size >= -1 {
            return Ok(());
        }
        bug_log_if(&GLOBAL_CONTEXT, anyhow::Error::new(RequestError::InvalidArgument), &[]);
        Err(to_object_err(anyhow::Error::new(RequestError::InvalidArgument), &[]))
    }

pub(super) async fn check_preconditions(&mut self) -> Result<()> {
        if self.options.check_precond_fn.is_none() && !self.options.replica_lock_reconcile {
            return Ok(());
        }
        self.lock_for_preconditions().await?;
        // A destination read that fails for a reason other than not-found must not
        // be taken as a passed precondition or as absent lock state.
        let destination = match self.read_destination().await {
            Err(error) if !is_err_version_not_found(&error) && !is_err_object_not_found(&error) => return Err(error),
            destination => destination,
        };
        if let Some(existing) = self.evaluate_precondition(destination).await? {
            self.reconcile_replica_state(&existing);
        }
        Ok(())
    }

pub(super) async fn lock_for_preconditions(&mut self) -> Result<()> {
        if self.options.no_lock {
            return Ok(());
        }
        let lock = self.erasure_objects.new_ns_lock(self.bucket, self.object);
        let lock_context = lock.get_lock(&GLOBAL_CONTEXT, &self.erasure_objects.deps.operation_timeout).await?;
        self.precondition_lock = Some((lock, lock_context));
        self.options.no_lock = true;
        Ok(())
    }

pub(super) async fn read_destination(&self) -> Result<ObjectInfo> {
        let get_object_info = self.object_info_fn();
        get_object_info((*GLOBAL_CONTEXT).clone(), self.bucket.to_string(), self.object.to_string(), self.options.clone()).await
    }

// The stored object when there is one; an error when the request has to be refused.
    pub(super) async fn evaluate_precondition(&self, destination: Result<ObjectInfo>) -> Result<Option<ObjectInfo>> {
        let existing = match destination {
            Ok(existing) => existing,
            // if object doesn't exist return error for If-Match conditional requests
            // If-None-Match should be allowed to proceed for non-existent objects
            Err(error) if self.options.check_precond_fn.is_some() && self.options.has_if_match => return Err(error),
            Err(_) => return Ok(None),
        };
        if let Some(check) = &self.options.check_precond_fn
            && check(existing.clone()).await
        {
            return Err(PreConditionFailed {}.into());
        }
        Ok(Some(existing))
    }

// Re-read under the write lock, using the pools-layer resolver when
    // present. A missing version keeps the incoming accepted state; an
    // existing version contributes independently ordered lock and tags.
    pub(super) fn reconcile_replica_state(&mut self, existing: &ObjectInfo) {
        if !self.options.replica_lock_reconcile {
            return;
        }
        let user_defined = &mut self.options.user_defined;
        reconcile_stored_object_lock(user_defined, stored_object_lock_state(&existing.user_defined));
        let tagging_timestamp = existing.user_defined.get(&format!("{RESERVED_METADATA_PREFIX_LOWER}{TAGGING_TIMESTAMP}")).cloned().unwrap_or_default();
        reconcile_stored_object_tags(user_defined, &existing.user_tags, tagging_timestamp);
    }

// Writes the data into the temporary bucket and prepares the metadata of every drive.
    pub(super) async fn stage(&mut self, reader: &PutObjReader) -> Result<StagedObject> {
        let storage_disks = self.erasure_objects.get_disks();
        let mut user_defined = clone_mss(&self.options.user_defined);
        let layout = self.drive_layout(&storage_disks, &mut user_defined)?;
        let file_info = self.new_object_file_info(&layout, &mut user_defined)?;
        let parts_metadata = vec![file_info.clone(); storage_disks.len()];
        // Order disks according to erasure distribution
        let (online_disks, parts_metadata) = shuffle_disks_and_parts_metadata(&storage_disks, &parts_metadata, &file_info);
        let mut staged = StagedObject {
            user_defined,
            file_info,
            parts_metadata,
            online_disks,
            inline_buffers: Vec::new(),
            write_quorum: layout.write_quorum,
            temp_object: String::new(),
            size: 0,
        };
        self.write_shards(reader, &mut staged).await?;
        Ok(staged)
    }

// The number of blocks this object needs for data and parity; the write quorum is dataBlocks + 1 when both are equal.
    pub(super) fn drive_layout(&self, storage_disks: &[Option<Arc<dyn StorageAPI>>], user_defined: &mut HashMap<String, String>) -> Result<DriveLayout> {
        let parity_drives = self.parity_drives(storage_disks, user_defined)?;
        let data_drives = storage_disks.len() as isize - parity_drives;
        let write_quorum = if data_drives == parity_drives { data_drives + 1 } else { data_drives };
        Ok(DriveLayout { data_drives, parity_drives, write_quorum })
    }

// Get parity drive count based on storage class metadata
    pub(super) fn parity_drives(&self, storage_disks: &[Option<Arc<dyn StorageAPI>>], user_defined: &mut HashMap<String, String>) -> Result<isize> {
        let deps = &self.erasure_objects.deps;
        let max_parity = storage_disks.len() as isize / 2;
        if self.options.max_parity {
            return Ok(max_parity);
        }
        let storage_class = user_defined.get(xhttp::AMZ_STORAGE_CLASS).cloned().unwrap_or_default();
        let configured = deps.storage_class.snapshot().get_parity_for_sc(&storage_class) as isize;
        let parity_drives = if configured < 0 { self.erasure_objects.default_parity_count as isize } else { configured };
        if !deps.storage_class.snapshot().availability_optimized() {
            return Ok(parity_drives);
        }
        // If we have offline disks upgrade the number of erasure codes for this object.
        let offline_drives = storage_disks.iter().filter(|disk| !disk.as_ref().is_some_and(|disk| disk.is_online())).count() as isize;
        if offline_drives >= (storage_disks.len() as isize + 1) / 2 {
            // if offline drives are more than 50% of the drives
            // we have no quorum, we shouldn't proceed just
            // fail at that point.
            return Err(to_object_err(anyhow::Error::new(ErasureError::WriteQuorum), &[self.bucket, self.object]));
        }
        let upgraded = (parity_drives + offline_drives).min(max_parity);
        if upgraded != parity_drives {
            user_defined.insert(S3LITE_ERASURE_UPGRADED.to_string(), format!("{parity_drives}->{upgraded}"));
        }
        Ok(upgraded)
    }

pub(super) fn new_object_file_info(&self, layout: &DriveLayout, user_defined: &mut HashMap<String, String>) -> Result<FileInfo> {
        let mut file_info = self.erasure_objects.deps.place_shards(new_file_info(&path_join(&[self.bucket, self.object]), layout.data_drives, layout.parity_drives), self.bucket, self.object)?;
        file_info.version_id = self.options.version_id.clone();
        if self.options.versioned && file_info.version_id.is_empty() {
            file_info.version_id = must_get_uuid();
        }
        file_info.data_dir = must_get_uuid();
        let encoded_checksum = user_defined.get(REPLICATION_SSEC_CHECKSUM_HEADER).cloned().unwrap_or_default();
        if !encoded_checksum.is_empty() {
            if let Ok(checksum) = StdEncoding.decode(&encoded_checksum) {
                file_info.checksum = Some(checksum);
            }
            user_defined.remove(REPLICATION_SSEC_CHECKSUM_HEADER);
        }
        Ok(file_info)
    }

pub(super) fn erasure_coder(&self, file_info: &FileInfo) -> Result<Erasure> {
        let erasure = &file_info.erasure;
        new_erasure(&GLOBAL_CONTEXT, erasure.data_blocks, erasure.parity_blocks, erasure.block_size)
            .map(|coder| coder.with_pool(self.erasure_objects.deps.byte_pool.clone()))
            .map_err(|error| self.object_error(error))
    }

// Fetch buffer for I/O, returns from the pool if not allocates a new one and returns.
    pub(super) fn encoding_buffer(&self, size: i64, block_size: i64) -> PooledBuffer {
        let pool = self.erasure_objects.deps.byte_pool.clone();
        let mut buffer: PooledBuffer = if size == 0 {
            scopeguard::guard(vec![0u8; 1], Box::new(|_buffer| {})) // Allocate at least a byte to reach EOF
        } else if size >= block_size || size == -1 {
            let returning_pool = pool.clone();
            scopeguard::guard(pool.get_value(), Box::new(move |buffer| returning_pool.put(buffer)))
        } else {
            // No need to allocate fully blockSizeV1 buffer if the incoming data is smaller.
            scopeguard::guard(vec![0u8; size as usize], Box::new(|_buffer| {}))
        };
        buffer.truncate(block_size as usize);
        buffer
    }

// `sizes` are the bytes a shard takes of a full block and the bytes of the object in one shard file.
    pub(super) fn open_writers(&self, erasure: Erasure, staged: &StagedObject, sizes: (i64, i64), inline: bool) -> ShardWriters {
        let temp_path = path_join(&[&staged.temp_object, &staged.file_info.data_dir, "part.1"]);
        let (shard_size, shard_file_size) = sizes;
        let mut shard_writers = ShardWriters::new(erasure, staged.online_disks.len(), inline);
        for (index, disk) in staged.online_disks.iter().enumerate() {
            let Some(disk) = disk.as_ref().filter(|disk| disk.is_online()) else {
                continue;
            };
            if inline {
                shard_writers.open_inline(index, sizes);
                continue;
            }
            let erasure = &shard_writers.erasure;
            let shard_io = erasure.shard_io(self.erasure_objects.deps.engine.drive_max_timeout());
            shard_writers.writers[index] = Some(new_bitrot_writer(disk.clone(), &ShardFileSpec { origvolume: self.bucket, volume: self.erasure_objects.sys().tmp(), file_path: &temp_path, length: shard_file_size, shard_size }, shard_io));
        }
        shard_writers
    }

pub(super) async fn write_shards(&mut self, reader: &PutObjReader, staged: &mut StagedObject) -> Result<()> {
        let erasure = self.erasure_coder(&staged.file_info)?;
        staged.temp_object = must_get_uuid();
        self.temp_object = Some(staged.temp_object.clone());
        let size = reader.size();
        let block_size = staged.file_info.erasure.block_size;
        let (shard_size, [actual_file_size, shard_file_size]) = erasure.shard_sizes([reader.reader.actual_size(), size])?;
        let mut buffer = self.encoding_buffer(size, block_size);
        let inline = self.erasure_objects.deps.storage_class.snapshot().should_inline(actual_file_size, self.options.versioned);
        let mut shard_writers = self.open_writers(erasure, staged, (shard_size, shard_file_size), inline);
        let mut source = Self::encoding_source(reader, size, block_size);
        let written = shard_writers.encode(&mut *source, &mut buffer, staged.write_quorum as i64).await.map_err(|error| self.object_error(error))?;
        // Should return IncompleteBody{} error when reader has fewer bytes
        // than specified in request header.
        if written < size {
            return Err(self.incomplete_body());
        }
        shard_writers.retain_online(&mut staged.online_disks);
        staged.inline_buffers = shard_writers.inline_buffers;
        staged.size = written;
        Ok(())
    }
}
