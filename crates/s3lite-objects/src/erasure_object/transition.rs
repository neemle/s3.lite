use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::prelude::Arc;
use crate::prelude::HashMap;
use crate::internal::event;
use crate::admin_types;
use crate::internal::bucket::lifecycle;
use crate::erasure_object::read_window::ReadWindow;
use crate::erasure_object::object_snapshot::ObjectSnapshot;
use crate::erasure_object::disk_set::DiskSet;

#[cfg(test)]
mod transition_tests;

// Moves the data of an object to the remote tier, as read from the drives of the set.
pub(super) struct Transition<'a> {
    pub(super) erasure_objects: &'a ErasureObjects,
    pub(super) bucket: &'a str,
    pub(super) object: &'a str,
    pub(super) options: &'a ObjectOptions,
    pub(super) tier_driver: Arc<dyn WarmBackend>,
}

impl Transition<'_> {
pub(super) fn object_error(&self, error: Error) -> Error {
        to_object_err(error, &[self.bucket, self.object])
    }

pub(super) fn object_info(&self, file_info: &FileInfo) -> ObjectInfo {
        file_info.to_object_info(&HostDecrypter(self.erasure_objects.deps.host), self.bucket, self.object, self.options.versioned || self.options.version_suspended)
    }

pub(super) async fn run(&self) -> Result<()> {
        let Some((mut file_info, meta_arr, online_disks)) = self.load_current().await? else {
            return Ok(());
        };
        let trace_fn = self.erasure_objects.deps.ilm.lifecycle_sys().trace(self.object_info(&file_info));
        let destination = gen_transition_obj_name(&self.erasure_objects.deps.node.deployment_id(), self.bucket);
        let remote_version = self.upload(&file_info, meta_arr, online_disks, &destination).await.inspect_err(|error| trace_fn(ILM_TRANSITION, None, Some(error)))?;
        file_info.transition_status = lifecycle::TRANSITION_COMPLETE.to_string();
        file_info.transitioned_obj_name = destination;
        file_info.transition_tier = self.options.transition.tier.clone();
        file_info.transition_version_id = remote_version;

        let storage_disks = self.erasure_objects.get_disks();
        let result = self.erasure_objects.delete_object_version(ObjectRef::new(self.bucket, self.object), &file_info, false, false).await;
        self.erasure_objects.add_partial_if_offline(self.bucket, self.object, &self.options.version_id, &storage_disks);

        let object_info = self.object_info(&file_info);
        self.send_event(object_info.clone(), result.is_ok());
        let lifecycle_tags = self.options.lifecycle_audit_event.tags();
        audit_log_lifecycle(self.erasure_objects.deps.host, &GLOBAL_CONTEXT, object_info, (ILM_TRANSITION, lifecycle_tags), Arc::from(trace_fn));
        result
    }

fn send_event(&self, object_info: ObjectInfo, succeeded: bool) {
        let deps = &self.erasure_objects.deps;
        send_event_to(deps.app, EventArgs {
            event_name: if succeeded { event::OBJECT_TRANSITION_COMPLETE } else { event::OBJECT_TRANSITION_FAILED },
            bucket_name: self.bucket.to_string(),
            object: object_info,
            user_agent: "Internal: [ILM-Transition]".to_string(),
            host: deps.node.local_node_name(),
            ..Default::default()
        });
    }

async fn fetch(&self) -> Result<(FileInfo, Vec<FileInfo>, DiskSet)> {
        self.erasure_objects.get_object_file_info(self.bucket, self.object, self.options, true).await.map_err(|error| self.object_error(error))
    }

// The metadata of the object to transition; None when it is transitioned already.
    async fn load_current(&self) -> Result<Option<(FileInfo, Vec<FileInfo>, DiskSet)>> {
        let mut current = self.fetch().await?;
        self.verify_queued(&current.0)?;
        // if object already transitioned, return
        if current.0.transition_status == lifecycle::TRANSITION_COMPLETE {
            return Ok(None);
        }
        if current.0.xlv1 {
            current = self.migrate_format().await?;
        }
        Ok(Some(current))
    }

// Verify that the object queued for transition is identical to that on disk.
    fn verify_queued(&self, file_info: &FileInfo) -> Result<()> {
        let options = self.options;
        if file_info.deleted {
            if options.version_id.is_empty() {
                return Err(self.object_error(anyhow::Error::new(StorageError::FileNotFound)));
            }
            // Make sure to return object info to provide extra information.
            return Err(self.object_error(anyhow::Error::new(RequestError::MethodNotAllowed)));
        }
        if options.m_time != file_info.mod_time || !options.transition.e_tag.eq_ignore_ascii_case(&extract_e_tag(&file_info.metadata)) {
            return Err(self.object_error(anyhow::Error::new(StorageError::FileNotFound)));
        }
        Ok(())
    }

// HealObject migrates the object to the latest format. Among other things this changes
    // the data directory and possibly the data itself (if data is inlined), so the metadata is fetched again.
    async fn migrate_format(&self) -> Result<(FileInfo, Vec<FileInfo>, DiskSet)> {
        let heal_options = admin_types::HealOpts { no_lock: true, ..Default::default() };
        let (_, heal_error) = self.erasure_objects.heal_object(&GLOBAL_CONTEXT, ObjectRef::new(self.bucket, self.object), "", heal_options).await;
        if let Some(error) = heal_error {
            return Err(error);
        }
        self.fetch().await
    }

// Streams the object from the drives to the tier; returns the version id on the remote tier.
    async fn upload(&self, file_info: &FileInfo, meta_arr: Vec<FileInfo>, online_disks: DiskSet, destination: &str) -> Result<String> {
        // TODO(port): Go uses xioutil.WaitPipe (io.Pipe + WaitGroup); here an async in-memory duplex stream
        // carries the data and the writer task is joined to emulate the wait group.
        let (pipe_reader, mut pipe_writer) = tokio::io::duplex(64 * 1024);
        let reader_task = {
            let erasure_objects = self.erasure_objects.clone();
            let (bucket, object, file_info) = (self.bucket.to_string(), self.object.to_string(), file_info.clone());
            tokio::spawn(async move {
                let result = erasure_objects.get_object_with_file_info(ObjectRef::new(&bucket, &object), ReadWindow { start_offset: 0, length: file_info.size }, &mut pipe_writer, ObjectSnapshot { file_info: &file_info, meta_arr, online_disks }).await;
                drop(pipe_writer);
                result
            })
        };
        // preserve the original name of the object on the remote tier object metadata.
        // this is just for future reverse lookup() purposes (applies only for new objects)
        // does not apply retro-actively on already transitioned objects.
        let metadata = HashMap::from([("name".to_string(), self.object.to_string())]);
        let uploaded = self.tier_driver.put_with_meta(destination, Box::new(pipe_reader), file_info.size, metadata).await;
        // The pipe reader is consumed by the upload; once dropped a still running writer fails with a broken pipe.
        let read_error = match reader_task.await {
            Ok(Err(error)) => Some(error),
            Ok(Ok(())) => None,
            Err(join_error) => Some(anyhow!("{join_error}")),
        };
        // Go: pw.CloseWithError(err) hands the read error to the tier PUT; the in-memory stream of the port only
        // reports EOF, so the writer error (the cause) wins over the resulting short-read error of the PUT.
        match read_error {
            Some(error) => Err(error),
            None => uploaded.map(|version| version.to_string()),
        }
    }
}
