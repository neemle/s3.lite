use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::internal::crypto;
use crate::erasure_object::info_version::{delete_marker_error, holds_inline_data};
use crate::erasure_object::read_lock_hold::ReadLockHold;
use crate::erasure_object::read_window::ReadWindow;
use crate::erasure_object::object_snapshot::ObjectSnapshot;

// One GetObjectNInfo call: what is read and how, and the lock held while the metadata is verified.
pub(super) struct ObjectReadSession<'a> {
    pub(super) objects: &'a ErasureObjects,
    pub(super) object: ObjectRef<'a>,
    pub(super) range: Option<&'a HTTPRangeSpec>,
    pub(super) headers: &'a ::http::HeaderMap,
    pub(super) options: ObjectOptions,
    pub(super) lock: ReadLockHold,
}

impl ObjectReadSession<'_> {
pub(super) async fn open(&mut self) -> Result<GetObjectReader> {
        let ObjectRef { bucket, object } = self.object;
        let (file_info, meta_arr, online_disks) = self.objects.get_object_file_info(bucket, object, &self.options, true).await.map_err(|error| to_object_err(error, &[bucket, object]))?;
        let obj_info = file_info.to_object_info(&HostDecrypter(self.objects.deps.host), bucket, object, self.options.versioned || self.options.version_suspended);
        if obj_info.delete_marker {
            // Make sure to return object info to provide extra information.
            return Err(with_object_info(obj_info.clone(), delete_marker_error(bucket, object, self.options.version_id.is_empty())));
        }
        // Set NoDecryption for SSE-C objects and if replication request
        if crypto::SSEC.is_encrypted(&obj_info.user_defined) && self.options.replication_request {
            self.options.no_decryption = true;
        }
        if obj_info.size == 0 {
            return self.open_empty(obj_info).await;
        }
        if obj_info.is_remote() {
            return self.open_remote(&obj_info).await;
        }
        self.open_streaming(obj_info, ObjectSnapshot { file_info: &file_info, meta_arr, online_disks }).await
    }

// Zero byte objects don't even need to further initialize pipes etc.
    async fn open_empty(&self, obj_info: ObjectInfo) -> Result<GetObjectReader> {
        self.range.cloned().get_offset_length(obj_info.size)?;
        let mut reader = new_get_object_reader_from_reader(Box::new(std::io::Cursor::new(Vec::<u8>::new())), obj_info.clone(), &self.options, Vec::new()).await?;
        // With no data, the reader above cannot authenticate an SSE-C key the
        // way NewGetObjectReader does. Check it after the preconditions so zero
        // and non-zero reads preserve the same error ordering.
        if let Err(error) = check_ssec_read_key(self.headers, &obj_info, &self.options) {
            let _ = reader.close(); // Go ignores the returned error
            return Err(error);
        }
        Ok(reader)
    }

async fn open_remote(&mut self, obj_info: &ObjectInfo) -> Result<GetObjectReader> {
        let deps = &self.objects.deps;
        let read = TransitionedObjectRead {
            config: deps.host,
            tiers: deps.tiers,
            ctx: &GLOBAL_CONTEXT,
            object: self.object,
            range: self.range,
            headers: self.headers,
            info: obj_info,
            options: self.options.clone(),
        };
        let mut reader = read.open().await?;
        reader.with_cleanup_funcs(self.lock.hand_over());
        Ok(reader)
    }

async fn open_streaming(&mut self, obj_info: ObjectInfo, snapshot: ObjectSnapshot<'_>) -> Result<GetObjectReader> {
        let (mut reader_builder, start_offset, length) = new_get_object_reader(self.objects.deps.host, self.range.cloned(), obj_info, &self.options, self.headers).await?;
        let in_memory = holds_inline_data(snapshot.file_info);
        let objects = self.objects.clone();
        let (bucket, object) = (self.object.bucket.to_string(), self.object.object.to_string());
        let file_info = snapshot.file_info.clone();
        let (meta_arr, online_disks) = (snapshot.meta_arr, snapshot.online_disks);
        let window = ReadWindow { start_offset, length };
        let (pipe_reader, pipe) = s3lite_rt::io::spawn_pipe(4, move |writer| {
            Box::pin(async move {
                let snapshot = ObjectSnapshot { file_info: &file_info, meta_arr, online_disks };
                objects.get_object_with_file_info(ObjectRef::new(&bucket, &object), window, writer, snapshot).await.map_err(s3lite_errkit::Shared::into_io)
            })
        });
        // Cleanup function to cause the task above to exit, in
        // case of incomplete read; it returns once the task is gone.
        let mut cleanup: Vec<Box<dyn FnOnce() + Send>> = vec![Box::new(move || pipe.close_and_wait())];
        if !in_memory {
            cleanup.extend(self.lock.hand_over());
        }
        reader_builder(Box::new(pipe_reader), self.headers, cleanup).await
    }
}
