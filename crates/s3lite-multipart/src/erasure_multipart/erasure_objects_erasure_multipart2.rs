use crate::prelude::*;
use crate::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as RawURLEncoding;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::pkg::sync::errgroup;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart2 {
    fn get_upload_id_dir(&self, bucket: &str, object: &str, upload_id: &str) -> String;
    fn get_multipart_sha_dir(&self, bucket: &str, object: &str) -> String;
    // checkUploadIDExists - verify if a given uploadID exists and is valid.
    async fn check_upload_id_exists(&self, bucket: &str, object: &str, upload_id: &str, write: bool) -> Result<(FileInfo, Vec<FileInfo>)>;
    async fn read_upload_metadata(&self, bucket: &str, object: &str, upload_id: &str, write: bool) -> Result<(FileInfo, Vec<FileInfo>)>;
    /// The metadata of an upload, with the lookup errors mapped to object errors.
    async fn existing_upload(&self, upload: UploadRef<'_>, write: bool) -> Result<(FileInfo, Vec<FileInfo>)>;
    // cleanupMultipartPath removes all extraneous files and parts from the multipart folder, this is used per CompleteMultipart.
    // do not use this function outside of completeMultipartUpload()
    async fn cleanup_multipart_path(&self, paths: &[String]);
    // Clean-up the old multipart uploads. Should be run in a Go routine.
    async fn cleanup_stale_uploads(&self);
}

impl ErasureObjectsErasureMultipart2 for ErasureObjects {
    fn get_upload_id_dir(&self, bucket: &str, object: &str, upload_id: &str) -> String {
        let mut upload_uuid = upload_id.to_string();
        let upload_bytes = RawURLEncoding.decode(upload_id);
        if let Ok(upload_bytes) = upload_bytes {
            let text = String::from_utf8_lossy(&upload_bytes).to_string();
            let slc: Vec<&str> = text.splitn(2, '.').collect();
            if slc.len() == 2 {
                upload_uuid = slc[1].to_string();
            }
        }
        path_join(&[&self.get_multipart_sha_dir(bucket, object), &upload_uuid])
    }

    fn get_multipart_sha_dir(&self, bucket: &str, object: &str) -> String {
        get_sha256_hash(path_join(&[bucket, object]).as_bytes())
    }

    // checkUploadIDExists - verify if a given uploadID exists and is valid.
    async fn check_upload_id_exists(&self, bucket: &str, object: &str, upload_id: &str, write: bool) -> Result<(FileInfo, Vec<FileInfo>)> {
        // map StorageError::FileNotFound -> PeerError::UploadIDNotFound
        match self.read_upload_metadata(bucket, object, upload_id, write).await {
            Err(err) if s3lite_errkit::has(&err, &StorageError::FileNotFound) => Err(anyhow::Error::new(PeerError::UploadIDNotFound)),
            found => found,
        }
    }

    async fn read_upload_metadata(&self, bucket: &str, object: &str, upload_id: &str, write: bool) -> Result<(FileInfo, Vec<FileInfo>)> {
        let upload_id_path = self.get_upload_id_dir(bucket, object, upload_id);
        let storage_disks = self.get_disks();

        // Read metadata associated with the object from all disks.
        let (parts_metadata, mut errs) = read_all_file_info(&GLOBAL_CONTEXT, &storage_disks, &VersionSource { origbucket: bucket, bucket: self.sys().multipart(), object: &upload_id_path, version_id: "", read_data: false, healing: false }).await;

        let (read_quorum, write_quorum) = object_quorum_from_meta(&GLOBAL_CONTEXT, &parts_metadata, &mut errs, self.default_parity_count as i64)?;
        if read_quorum < 0 {
            return Err(anyhow::Error::new(ErasureError::ReadQuorum));
        }
        if write_quorum < 0 {
            return Err(anyhow::Error::new(ErasureError::WriteQuorum));
        }
        let quorum = if write { write_quorum } else { read_quorum };

        // List all online disks.
        let (_, mod_time, etag) = list_online_disks(&storage_disks, &parts_metadata, &errs, quorum);

        let reduced = if write {
            reduce_write_quorum_errs(&GLOBAL_CONTEXT, &mut errs, &OBJECT_OP_IGNORED_ERRS, write_quorum)
        } else {
            reduce_read_quorum_errs(&GLOBAL_CONTEXT, &mut errs, &OBJECT_OP_IGNORED_ERRS, read_quorum)
        };
        if let Some(err) = reduced {
            return Err(err);
        }

        // Pick one from the first valid metadata.
        let file_info = pick_valid_file_info(&GLOBAL_CONTEXT, &parts_metadata, mod_time, &etag, quorum)?;
        Ok((file_info, parts_metadata))
    }

    /// The metadata of an upload, with the lookup errors mapped to object errors.
    async fn existing_upload(&self, upload: UploadRef<'_>, write: bool) -> Result<(FileInfo, Vec<FileInfo>)> {
        self.check_upload_id_exists(upload.bucket, upload.object, upload.upload_id, write).await.map_err(|err| {
            if s3lite_errkit::has(&err, &StorageError::VolumeNotFound) {
                to_object_err(err, &[upload.bucket])
            } else {
                to_object_err(err, &[upload.bucket, upload.object, upload.upload_id])
            }
        })
    }

    // cleanupMultipartPath removes all extraneous files and parts from the multipart folder, this is used per CompleteMultipart.
    // do not use this function outside of completeMultipartUpload()
    async fn cleanup_multipart_path(&self, paths: &[String]) {
        let storage_disks = self.get_disks();

        let group = errgroup::with_n_errs(storage_disks.len());
        for (index, disk) in storage_disks.iter().enumerate() {
            if disk.is_none() {
                continue;
            }
            let disk = disk.clone().unwrap();
            let paths = paths.to_vec();
            let sys = self.sys().clone();
            group.go(async move {
                let _ = disk.delete_bulk(&GLOBAL_CONTEXT, sys.multipart().to_string(), paths).await;
                Ok(())
            }, index);
        }
        group.wait().await;
    }

    // Clean-up the old multipart uploads. Should be run in a Go routine.
    async fn cleanup_stale_uploads(&self) {
        // run multiple cleanup's local to this server.
        let mut wg = Vec::new();
        for disk in self.get_local_disks() {
            wg.push(async move {
                self.cleanup_stale_uploads_on_disk(disk).await;
            });
        }
        futures::future::join_all(wg).await;
    }
}
