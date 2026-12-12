use crate::prelude::*;
use crate::*;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::pkg::sync::errgroup;
use crate::internal::{hash, logger};
use crate::erasure_multipart::read_part::scan_part_number;
use crate::erasure_multipart::part_write::PartWrite;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart5 {
    /// Validate input data size and it can never be less than zero.
    fn check_reader_size(reader: &PutObjReader) -> Result<()>;
    // PutObjectPart - reads incoming stream and internally erasure codes
    // them. This call is similar to single put operation but it is part
    // of the multipart transaction.
    //
    // Implements S3 compatible Upload Part API.
    async fn put_object_part(&self, part: PartRef<'_>, reader: &mut PutObjReader, options: ObjectOptions) -> Result<PartInfo>;
    /// The checksum type of the upload and whether the parts carry one; the part must carry the checksum type of the upload.
    fn check_part_checksum_type(upload: UploadRef<'_>, file_info: &FileInfo, reader: &PutObjReader) -> Result<(hash::ChecksumType, bool)>;
    // GetMultipartInfo returns multipart metadata uploaded during newMultipartUpload, used
    // by callers to verify object states
    // - encrypted
    // - compressed
    // Does not contain currently uploaded parts by design.
    async fn get_multipart_info(&self, bucket: &str, object: &str, upload_id: &str, options: ObjectOptions) -> Result<MultipartInfo>;
    async fn list_parts(&self, online_disks: &[Option<Arc<dyn StorageAPI>>], part_path: &str, read_quorum: isize) -> Result<Vec<i32>>;
    async fn list_part_dir(disk: Option<Arc<dyn StorageAPI>>, sys: SysDirs, part_path: String) -> Result<Vec<String>>;
    /// The file names each drive lists under the part path.
    async fn list_part_files(&self, online_disks: &[Option<Arc<dyn StorageAPI>>], part_path: &str, read_quorum: isize) -> Result<Vec<Vec<String>>>;
}

impl ErasureObjectsErasureMultipart5 for ErasureObjects {

    /// Validate input data size and it can never be less than zero.
    fn check_reader_size(reader: &PutObjReader) -> Result<()> {
        if reader.reader.clone().size() < -1 {
            bug_log_if(&GLOBAL_CONTEXT, anyhow::Error::new(RequestError::InvalidArgument), &[logger::ERROR_KIND]);
            return Err(to_object_err(anyhow::Error::new(RequestError::InvalidArgument), &[]));
        }
        Ok(())
    }

    // PutObjectPart - reads incoming stream and internally erasure codes
    // them. This call is similar to single put operation but it is part
    // of the multipart transaction.
    //
    // Implements S3 compatible Upload Part API.
    async fn put_object_part(&self, part: PartRef<'_>, reader: &mut PutObjReader, options: ObjectOptions) -> Result<PartInfo> {
        let PartRef { upload, part_id } = part;
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "PutObjectPart", upload.object, self);
        }

        Self::check_reader_size(reader)?;

        // Validates if upload ID exists.
        let (file_info, _) = self.existing_upload(upload, true).await?;
        let write_quorum = file_info.write_quorum(self.default_w_quorum() as isize);
        let (expected_checksum_type, checksum_enabled) = Self::check_part_checksum_type(upload, &file_info, reader)?;

        // Need a unique name for the part being written in sysMetaBucket to
        // accommodate concurrent PutObjectPart requests
        let part_suffix = format!("part.{part_id}");
        // Random UUID and timestamp for temporary part file.
        let tmp_part = format!("{}x{}", must_get_uuid(), self.deps.clock.now().timestamp_nanos_opt().unwrap_or_default());
        let mut part_write = PartWrite {
            set: self,
            part,
            upload_id_path: self.get_upload_id_dir(upload.bucket, upload.object, upload.upload_id),
            online_disks: shuffle_disks(&self.get_disks(), &file_info.erasure.distribution),
            tmp_part_path: path_join(&[&tmp_part, &part_suffix]),
            part_suffix,
            file_info,
            write_quorum,
            expected_checksum_type,
            checksum_enabled,
            options,
        };

        // Delete the temporary object part. If PutObjectPart succeeds there would be nothing to delete.
        let written = part_write.write(reader).await;
        if written.is_err() || count_online_disks(&part_write.online_disks) != part_write.online_disks.len() {
            self.delete_all(self.sys().tmp(), &tmp_part).await;
        }
        written
    }

    /// The checksum type of the upload and whether the parts carry one; the part must carry the checksum type of the upload.
    fn check_part_checksum_type(upload: UploadRef<'_>, file_info: &FileInfo, reader: &PutObjReader) -> Result<(hash::ChecksumType, bool)> {
        let (expected_checksum_type, checksum_enabled) = multipart_checksum_type(&file_info.metadata);
        if checksum_enabled {
            let got = reader.content_checksum_type();
            if !expected_checksum_type.is_set() || !got.is_set() || got.base() != expected_checksum_type {
                let missing = anyhow!("checksum missing, want {:?}, got {:?}", file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM.get()).cloned().unwrap_or_default(), got.string());
                return Err(InvalidArgument { bucket: upload.bucket.to_string(), object: file_info.name.clone(), err: Some(missing.into()), ..Default::default() }.into());
            }
        }
        Ok((expected_checksum_type, checksum_enabled))
    }

    // GetMultipartInfo returns multipart metadata uploaded during newMultipartUpload, used
    // by callers to verify object states
    // - encrypted
    // - compressed
    // Does not contain currently uploaded parts by design.
    async fn get_multipart_info(&self, bucket: &str, object: &str, upload_id: &str, options: ObjectOptions) -> Result<MultipartInfo> {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "GetMultipartInfo", object, self);
        }

        let (file_info, _) = self.existing_upload(UploadRef::new(bucket, object, upload_id), false).await?;

        Ok(MultipartInfo {
            bucket: bucket.to_string(),
            object: object.to_string(),
            upload_id: upload_id.to_string(),
            user_defined: clone_mss(&file_info.metadata),
            ..Default::default()
        })
    }

    async fn list_parts(&self, online_disks: &[Option<Arc<dyn StorageAPI>>], part_path: &str, read_quorum: isize) -> Result<Vec<i32>> {
        let listings = self.list_part_files(online_disks, part_path, read_quorum).await?;

        let mut part_quorum_map: HashMap<i32, i32> = HashMap::new();
        for drive_parts in &listings {
            // part files can be either part.N or part.N.meta
            let mut file_counts: HashMap<i32, i32> = HashMap::with_capacity(drive_parts.len());
            for part_num in drive_parts.iter().filter_map(|name| scan_part_number(name)) {
                *file_counts.entry(part_num).or_insert(0) += 1;
            }
            // Include only part.N.meta files with corresponding part.N
            for (part_num, _) in file_counts.into_iter().filter(|(_, count)| *count >= 2) {
                *part_quorum_map.entry(part_num).or_insert(0) += 1;
            }
        }

        let mut part_nums: Vec<i32> = part_quorum_map.into_iter().filter(|(_, count)| (*count as isize) >= read_quorum).map(|(part_num, _)| part_num).collect();
        part_nums.sort();
        Ok(part_nums)
    }

    async fn list_part_dir(disk: Option<Arc<dyn StorageAPI>>, sys: SysDirs, part_path: String) -> Result<Vec<String>> {
        let Some(disk) = disk else {
            return Err(anyhow::Error::new(StorageError::DiskNotFound));
        };
        disk.list_dir(&GLOBAL_CONTEXT, sys.multipart().to_string(), StoragePath::new(sys.multipart().to_string(), part_path), -1).await
    }

    /// The file names each drive lists under the part path.
    async fn list_part_files(&self, online_disks: &[Option<Arc<dyn StorageAPI>>], part_path: &str, read_quorum: isize) -> Result<Vec<Vec<String>>> {
        let group = errgroup::with_n_errs(online_disks.len());

        let listings: Arc<Mutex<Vec<Vec<String>>>> = Arc::new(Mutex::new(vec![Vec::new(); online_disks.len()]));
        // List uploaded parts from drives.
        let sys = self.sys().clone();
        for (index, disk) in online_disks.iter().enumerate() {
            let listing = Self::list_part_dir(disk.clone(), sys.clone(), part_path.to_string());
            let listings = listings.clone();
            group.spawn(
                async move {
                    listings.lock().unwrap()[index] = listing.await?;
                    Ok(())
                },
                index,
            );
        }

        if let Some(err) = reduce_read_quorum_errs(&GLOBAL_CONTEXT, &mut group.wait().await, &OBJECT_OP_IGNORED_ERRS, read_quorum as i64) {
            return Err(err);
        }

        let listings = listings.lock().unwrap().clone();
        Ok(listings)
    }
}
