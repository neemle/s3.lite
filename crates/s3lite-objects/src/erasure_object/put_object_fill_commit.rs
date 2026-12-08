use crate::prelude::*;
use crate::*;
use crate::StagedReplica;
use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::internal::crypto;
use crate::internal::config::storageclass;
use crate::pkg::mimedb;
use crate::erasure_object::delete_version::{logical_size, rename_data};
use crate::erasure_object::staged_object::StagedObject;
use crate::erasure_object::put_object::PutObject;

impl PutObject<'_> {
pub(super) fn encoding_source(reader: &PutObjReader, size: i64, block_size: i64) -> Box<dyn tokio::io::AsyncRead + Send + Unpin> {
        if size >= BIG_FILE_THRESHOLD {
            // We use 2 buffers, so we always have a full buffer of input.
            return Box::new(s3lite_rt::io::ReadAhead::spawn_async(reader.reader.clone_reader(), 2, block_size as usize));
        }
        Box::new(reader.reader.clone_reader())
    }

// Checksum, ETag, content type and the per drive metadata of the staged object.
    pub(super) fn fill_metadata(&self, staged: &mut StagedObject, reader: &PutObjReader) -> Result<()> {
        let (kind, encrypted) = crypto::is_encrypted(&staged.user_defined);
        let actual_size = logical_size(reader.reader.actual_size(), staged.size, &staged.file_info, encrypted);
        self.set_checksum(staged, reader)?;
        self.finalize_user_defined(staged, reader, kind == crypto::S3);
        self.fill_parts_metadata(staged, actual_size);
        Ok(())
    }

pub(super) fn set_checksum(&self, staged: &mut StagedObject, reader: &PutObjReader) -> Result<()> {
        let Some(mut checksum) = self.object_checksum(reader, staged.file_info.checksum.as_deref())? else {
            return Ok(());
        };
        if let Some(encrypt_fn) = &self.options.encrypt_fn {
            checksum = encrypt_fn("object-checksum", checksum.as_slice());
        }
        staged.file_info.checksum = Some(checksum);
        Ok(())
    }

// The checksum to store with the object, when this request determines one.
    pub(super) fn object_checksum(&self, reader: &PutObjReader, stored: Option<&[u8]>) -> Result<Option<Vec<u8>>> {
        // If ServerSideChecksum is wanted for this object, it takes precedence
        // over opts.WantChecksum.
        if self.options.want_server_side_checksum_type.is_set() {
            return self.server_side_checksum(reader).map(Some);
        }
        let Some(want) = self.options.want_checksum.as_ref().filter(|_| stored.is_none_or(<[u8]>::is_empty)) else {
            return Ok(None);
        };
        // Trailing headers checksums should now be filled. The reference shares the *Checksum with the
        // reader, which fills the value from the trailer at EOF; here the reader's current value is read
        // back.
        let mut want = want.clone();
        if want.type_.trailing()
            && let Some(trailer) = reader.checksum_reader.as_ref().and_then(|checksum_reader| checksum_reader.checksum())
        {
            want = trailer;
        }
        Ok(Some(want.append_to(Vec::new(), None)))
    }

pub(super) fn server_side_checksum(&self, reader: &PutObjReader) -> Result<Vec<u8>> {
        let wanted = self.options.want_server_side_checksum_type.base();
        let computed = reader.raw_server_side_checksum_result();
        match computed.filter(|checksum| checksum.type_.base() == wanted) {
            Some(mut checksum) => Ok(checksum.append_to(Vec::new(), None)),
            None => {
                let error = anyhow!("internal error: server-side checksum missing, invalid, or mismatched after reading object, want {:?}", self.options.want_server_side_checksum_type.string());
                bug_log_if(&GLOBAL_CONTEXT, &error, &[]);
                Err(self.object_error(error))
            }
        }
    }

pub(super) fn finalize_user_defined(&self, staged: &mut StagedObject, reader: &PutObjReader, sse_s3: bool) {
        let options = &self.options;
        let user_defined = &mut staged.user_defined;
        let md5_etag = reader.md5_current_hex_string();
        // A replicated SSE-S3 object does not preserve the incoming etag.
        let preserve = !options.preserve_e_tag.is_empty() && (!options.replication_request || !sse_s3);
        user_defined.insert("etag".to_string(), if preserve { options.preserve_e_tag.clone() } else { md5_etag });
        // Guess content-type from the extension if possible.
        if user_defined.get("content-type").is_none_or(String::is_empty) {
            user_defined.insert("content-type".to_string(), mimedb::type_by_extension(crate::domain::kernel::pathx::ext(self.object)));
        }
        // if storageClass is standard no need to save it as part of metadata.
        if user_defined.get(xhttp::AMZ_STORAGE_CLASS).is_some_and(|class| class == storageclass::STANDARD) {
            user_defined.remove(xhttp::AMZ_STORAGE_CLASS);
        }
    }

// Update `xl.meta` content of each disk: the part and checksum only where the shard was written.
    pub(super) fn fill_parts_metadata(&self, staged: &mut StagedObject, actual_size: i64) {
        let options = &self.options;
        let index_data = options.index_cb.as_ref().map(|callback| callback()).unwrap_or_default();
        let mod_time = if options.m_time.is_zero() { self.erasure_objects.deps.clock.now() } else { options.m_time };
        let inline = !staged.inline_buffers.is_empty();
        for (index, metadata) in staged.parts_metadata.iter_mut().enumerate() {
            if staged.online_disks[index].is_some() {
                metadata.data = staged.inline_buffers.get(index).and_then(Option::as_ref).map(|buffer| buffer.lock().unwrap().clone());
                // No need to add checksum to part. We already have it on the object.
                metadata.add_object_part_info(ObjectPartInfo { number: 1, size: staged.size, actual_size, mod_time, index: index_data.clone(), ..Default::default() });
                metadata.versioned = options.versioned || options.version_suspended;
                metadata.checksum = staged.file_info.checksum.clone();
            }
            metadata.metadata = staged.user_defined.clone();
            metadata.size = staged.size;
            metadata.mod_time = mod_time;
            if inline {
                metadata.set_inline_data();
            }
            if options.data_movement {
                metadata.set_data_mov();
            }
        }
    }

pub(super) async fn commit(&self, staged: StagedObject) -> Result<ObjectInfo> {
        let erasure_objects = self.erasure_objects;
        let object = ObjectRef::new(self.bucket, self.object);
        erasure_objects.with_object_write_lock(object, self.options.no_lock, &erasure_objects.deps.operation_timeout, self.commit_locked(staged)).await
    }

pub(super) async fn commit_locked(&self, mut staged: StagedObject) -> Result<ObjectInfo> {
        self.check_overwrite_allowed(&staged.file_info.version_id).await?;
        let versions = self.rename_into_place(&mut staged).await?;
        // Object info is the same in all disks, so we can pick
        // the first meta from online disk
        staged.file_info = staged.parts_metadata[first_online_disk(&staged.online_disks)].clone();
        self.queue_heal(versions, &staged);
        let mut file_info = staged.file_info;
        file_info.replication_state = self.options.put_replication_state();
        // we are adding a new version to this object under the namespace lock, so this is the latest version.
        file_info.is_latest = true;
        Ok(file_info.to_object_info(&HostDecrypter(self.erasure_objects.deps.host), self.bucket, self.object, self.options.versioned || self.options.version_suspended))
    }

// A locked object or version is not overwritten.
    pub(super) async fn check_overwrite_allowed(&self, version_id: &str) -> Result<()> {
        let options = &self.options;
        let erasure_objects = self.erasure_objects;
        if !options.replication_request && !options.replica_lock_reconcile && !options.data_movement && (version_id.is_empty() || version_id == NULL_VERSION_ID) {
            check_object_locked_for_overwrite(erasure_objects.deps.object_lock(), &GLOBAL_CONTEXT, (erasure_objects.sys(), self.bucket, self.object), &self.object_info_fn()).await.map_err(|error| self.object_error(error))?;
        }
        if options.refuse_locked_overwrite {
            check_version_locked_for_overwrite(&GLOBAL_CONTEXT, erasure_objects.sys(), (self.bucket, self.object, version_id), &self.object_info_fn(), options.transition.clone()).await.map_err(|error| self.object_error(error))?;
        }
        Ok(())
    }

// Renames the successfully written temporary object to the final location; returns the versions disparity.
    pub(super) async fn rename_into_place(&self, staged: &mut StagedObject) -> Result<Vec<u8>> {
        let erasure_objects = self.erasure_objects;
        let temp_bucket = erasure_objects.sys().tmp();
        erasure_objects.check_replica_content(&StagedReplica { bucket: self.bucket, object: self.object, stage_bucket: temp_bucket, stage_object: &staged.temp_object, metadata: &staged.parts_metadata, disks: &staged.online_disks, options: &self.options }).await.map_err(|error| self.object_error(error))?;
        let renamed = rename_data(&staged.online_disks, &RenameMove { src: StoragePath::new(temp_bucket, &staged.temp_object), dst: StoragePath::new(self.bucket, self.object) }, &staged.parts_metadata, staged.write_quorum).await;
        let (online_disks, versions, old_data_dir) = renamed.map_err(|error| self.rename_error(error))?;
        staged.online_disks = online_disks;
        erasure_objects.commit_rename_data_dir(ObjectRef::new(self.bucket, self.object), &old_data_dir, &staged.online_disks, staged.write_quorum).await.map_err(|error| self.object_error(error))?;
        Ok(versions)
    }

pub(super) fn rename_error(&self, error: Error) -> Error {
        // An in-quorum StorageError::FileNotFound means that client stream
        // prematurely closed and we do not find any xl.meta or
        // part.1's - in such a scenario we must return as if client
        // disconnected. This means that erasure.Encode() CreateFile()
        // did not do anything.
        if s3lite_errkit::has(&error, &StorageError::FileNotFound) {
            return self.incomplete_body();
        }
        self.object_error(error)
    }

// For speedtest objects do not attempt to heal them. When there is versions disparity we are healing
    // the content implicitly for all versions, we can avoid triggering another MRF heal for offline drives.
    pub(super) fn queue_heal(&self, versions: Vec<u8>, staged: &StagedObject) {
        let erasure_objects = self.erasure_objects;
        if self.options.speedtest {
            return;
        }
        if versions.is_empty() {
            // Whether a disk was initially or becomes offline
            // during this upload, send it to the MRF list.
            erasure_objects.add_partial_if_offline(self.bucket, self.object, &staged.file_info.version_id, &staged.online_disks);
            return;
        }
        erasure_objects.deps.heal.add_partial_op(PartialOperation {
            bucket: self.bucket.to_string(),
            object: self.object.to_string(),
            queued: Timestamp::now(),
            versions,
            set_index: erasure_objects.set_index as isize,
            pool_index: erasure_objects.pool_index as isize,
            ..Default::default()
        });
    }
}

// The first drive that is still online after the rename; `rename_data` keeps a drive in the slice
// only where its rename answered without an error, and it only returns Ok when a quorum of them did.
fn first_online_disk(disks: &[Option<Arc<dyn StorageAPI>>]) -> usize {
    disks.iter().position(|disk| disk.as_ref().is_some_and(|disk| disk.is_online())).unwrap_or_default()
}
