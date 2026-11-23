use s3lite_kernel::domain::kernel::pathjoin::path_join;
use anyhow::{Result, anyhow};
use crate::erasure_multipart::part_01_io_writer::ErasureObjectsErasureMultipart2;
use crate::erasure_multipart::part_04_impl_erasure_objects::ErasureObjectsErasureMultipart5;
use s3lite_erasure::cmd::{OBJECT_OP_IGNORED_ERRS, object_part_index_nums, reduce_read_quorum_errs};
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_objects::erasure::ErasureObjects;
use s3lite_objects::erasure_audit::audit_object_erasure_set;
use s3lite_ports::cmd::object_api_interface::ObjectOptions;
use s3lite_ports::ports::object::{ObjectLayer, PartsPage, UploadRef};
use s3lite_ports::ports::storage::StorageAPI;
use s3lite_s3client::pkg::set;
use s3lite_service_core::cmd::{BucketMetadataStore, clone_mss};
use s3lite_service_core::cmd::hub_ports::{NotificationRules, RemoteTargetAdministration};
use s3lite_types::cmd::{FileInfo, InvalidPart, ListPartsInfo, ObjectPartInfo, PartInfo, to_object_err};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::domain::types::erasure_errors::ErasureError;
use s3lite_types::prelude::Error;
use s3lite_types::reloc::api_shapes::MAX_PARTS_LIST;
use s3lite_xl_storage::cmd::disk;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use base64::Engine as _;
use s3lite_erasure::prelude::ReaderPtr as _;
use s3lite_erasure::prelude::ReqInfoPtr as _;
use s3lite_erasure::prelude::Store as _;
use s3lite_erasure::prelude::Type as _;
use s3lite_metacache::prelude::ReaderPtr as _;
use s3lite_metacache::prelude::ReqInfoPtr as _;
use s3lite_metacache::prelude::Store as _;
use s3lite_metacache::prelude::Type as _;
use s3lite_ports::prelude::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_ports::prelude::Type as _;
use s3lite_rpc_client::prelude::ReqInfoPtr as _;
use s3lite_service_core::cmd::Type as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::ReaderPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_service_core::prelude::Type as _;
use s3lite_types::prelude::ReaderPtr as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_types::prelude::Type as _;
use s3lite_xl_storage::prelude::ReaderPtr as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_xl_storage::prelude::Type as _;
use crate::internal::hash;
use crate::pkg::sync::errgroup;

/// The listing info of a stored part.
pub fn part_info_of(part: &ObjectPartInfo) -> PartInfo {
    let checksum_of = |algorithm: &str| part.checksums.as_ref().and_then(|checksums| checksums.get(algorithm)).cloned().unwrap_or_default();
    PartInfo {
        part_number: part.number as i32,
        last_modified: part.mod_time,
        e_tag: part.e_tag.clone(),
        size: part.size,
        actual_size: part.actual_size,
        checksum_crc32: checksum_of("CRC32"),
        checksum_crc32_c: checksum_of("CRC32C"),
        checksum_sha1: checksum_of("SHA1"),
        checksum_sha256: checksum_of("SHA256"),
        checksum_crc64_nvme: checksum_of("CRC64NVME"),
        ..Default::default()
    }
}

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart6 {
    // ListObjectParts - lists all previously uploaded parts for a given
    // object and uploadID.  Takes additional input of part-number-marker
    // to indicate where the listing should begin from.
    //
    // Implements S3 compatible ListObjectParts API. The resulting
    // ListPartsInfo structure is marshaled directly into XML and
    // replied back to the client.
    async fn list_object_parts(&self, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo>;
}

impl ErasureObjectsErasureMultipart6 for ErasureObjects {

    // ListObjectParts - lists all previously uploaded parts for a given
    // object and uploadID.  Takes additional input of part-number-marker
    // to indicate where the listing should begin from.
    //
    // Implements S3 compatible ListObjectParts API. The resulting
    // ListPartsInfo structure is marshaled directly into XML and
    // replied back to the client.
    async fn list_object_parts(&self, upload: UploadRef<'_>, page: PartsPage, options: ObjectOptions) -> Result<ListPartsInfo> {
        let UploadRef { bucket, object, upload_id } = upload;
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "ListObjectParts", object, self);
        }

        let (file_info, _) = match self.check_upload_id_exists(bucket, object, upload_id, false).await {
            Ok(found) => found,
            Err(error) => return Err(to_object_err(error, &[bucket, object, upload_id])),
        };

        // Limit output to maxPartsList.
        let max_parts = page.max_parts.min(MAX_PARTS_LIST as i32);
        let part_number_marker = page.part_number_marker.max(0);

        let mut result = Self::listing_stub(upload, &file_info, max_parts, part_number_marker);
        if max_parts == 0 {
            return Ok(result);
        }

        let listing = PartsListing::new(self, upload, &file_info);
        let part_numbers = listing.part_numbers_after(part_number_marker).await?;
        if part_numbers.is_empty() {
            return Ok(result);
        }

        // Read parts in quorum
        let stored_parts = listing.read(&part_numbers).await?;
        result.parts = stored_parts.iter().take(max_parts as usize).map(part_info_of).collect();
        if stored_parts.len() > result.parts.len() {
            result.is_truncated = true;
            // Make sure to fill next part number marker if IsTruncated is true for subsequent listing.
            result.next_part_number_marker = result.parts[result.parts.len() - 1].part_number;
        }

        Ok(result)
    }
}

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart7 {
    /// The result of a parts listing before the parts are added.
    fn listing_stub(upload: UploadRef<'_>, file_info: &FileInfo, max_parts: i32, part_number_marker: i32) -> ListPartsInfo;
}

impl ErasureObjectsErasureMultipart7 for ErasureObjects {
    /// The result of a parts listing before the parts are added.
    fn listing_stub(upload: UploadRef<'_>, file_info: &FileInfo, max_parts: i32, part_number_marker: i32) -> ListPartsInfo {
        ListPartsInfo {
            bucket: upload.bucket.to_string(),
            object: upload.object.to_string(),
            upload_id: upload.upload_id.to_string(),
            max_parts,
            part_number_marker,
            user_defined: clone_mss(&file_info.metadata),
            checksum_algorithm: file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM).cloned().unwrap_or_default(),
            checksum_type: file_info.metadata.get(hash::SRV_MULTIPART_CHECKSUM_TYPE).cloned().unwrap_or_default(),
            ..Default::default()
        }
    }
}

/// The parts of one upload as the drives hold them.
pub struct PartsListing<'a> {
    set: &'a ErasureObjects,
    upload: UploadRef<'a>,
    online_disks: Vec<Option<Arc<dyn StorageAPI>>>,
    read_quorum: isize,
    part_dir: String,
}

impl<'a> PartsListing<'a> {
    fn new(set: &'a ErasureObjects, upload: UploadRef<'a>, file_info: &FileInfo) -> Self {
        let upload_id_path = set.get_upload_id_dir(upload.bucket, upload.object, upload.upload_id);
        Self {
            set,
            upload,
            online_disks: set.get_disks(),
            read_quorum: file_info.read_quorum(set.default_r_quorum() as isize),
            part_dir: path_join(&[&upload_id_path, &file_info.data_dir]) + SLASH_SEPARATOR,
        }
    }

    /// The numbers of the parts that follow the marker, in quorum; empty when there is nothing to list.
    async fn part_numbers_after(&self, part_number_marker: i32) -> Result<Vec<i32>> {
        let part_numbers = match self.set.list_parts(&self.online_disks, &self.part_dir, self.read_quorum).await {
            Ok(part_numbers) => part_numbers,
            // This means that fi.DataDir, is not yet populated so we return an empty response.
            Err(error) if s3lite_errkit::has(&error, &StorageError::FileNotFound) => return Ok(Vec::new()),
            Err(error) => return Err(to_object_err(error, &[self.upload.bucket, self.upload.object, self.upload.upload_id])),
        };
        if part_number_marker <= 0 {
            return Ok(part_numbers);
        }

        let wide_numbers: Vec<i64> = part_numbers.iter().map(|&number| i64::from(number)).collect();
        let marker_index = object_part_index_nums(&wide_numbers, i64::from(part_number_marker));
        // A marker that is not present among what is present on the server, or that is at the end of the list, leaves nothing to list.
        if marker_index == -1 || (marker_index + 1) as usize >= part_numbers.len() {
            return Ok(Vec::new());
        }
        Ok(part_numbers[(marker_index + 1) as usize..].to_vec())
    }

    async fn read(&self, part_numbers: &[i32]) -> Result<Vec<ObjectPartInfo>> {
        let part_meta_paths: Vec<String> = part_numbers.iter().map(|number| path_join(&[&self.part_dir, &format!("part.{number}.meta")])).collect();
        read_parts(&self.online_disks, self.set.sys().multipart(), &part_meta_paths, part_numbers, self.read_quorum)
            .await
            .map_err(|error| to_object_err(error, &[self.upload.bucket, self.upload.object, self.upload.upload_id]))
    }
}

pub async fn read_parts(disks: &[Option<Arc<dyn StorageAPI>>], bucket: &str, part_meta_paths: &[String], part_numbers: &[i32], read_quorum: isize) -> Result<Vec<ObjectPartInfo>> {
    let reported = read_parts_from_disks(disks, bucket, part_meta_paths, read_quorum).await?;
    let quorum = PartsQuorum { reported, part_meta_paths, part_numbers, read_quorum };
    Ok((0..part_meta_paths.len()).map(|index| quorum.part_in_quorum(index)).collect())
}

/// What each drive reports about the parts; a drive that answered a different number of parts has an empty list.
async fn read_parts_from_disks(disks: &[Option<Arc<dyn StorageAPI>>], bucket: &str, part_meta_paths: &[String], read_quorum: isize) -> Result<Vec<Vec<Option<ObjectPartInfo>>>> {
    let group = errgroup::with_n_errs(disks.len());

    let reported: Arc<Mutex<Vec<Vec<Option<ObjectPartInfo>>>>> = Arc::new(Mutex::new(vec![Vec::new(); disks.len()]));
    // Rename file on all underlying storage disks.
    for (index, disk) in disks.iter().enumerate() {
        let disk = disk.clone();
        let reported = reported.clone();
        let bucket = bucket.to_string();
        let part_meta_paths = part_meta_paths.to_vec();
        group.go(
            async move {
                let Some(disk) = disk else {
                    return Err(anyhow::Error::new(StorageError::DiskNotFound));
                };
                let parts = disk.read_parts(&GLOBAL_CONTEXT, bucket, part_meta_paths).await?;
                reported.lock().unwrap()[index] = parts.into_iter().map(|part| part.map(|boxed| *boxed)).collect();
                Ok(())
            },
            index,
        );
    }

    if let Some(err) = reduce_read_quorum_errs(&GLOBAL_CONTEXT, &mut group.wait().await, &OBJECT_OP_IGNORED_ERRS, read_quorum as i64) {
        return Err(err);
    }
    let reported = reported.lock().unwrap().clone();
    Ok(reported)
}

/// Picks, for each part, what the drives agree on.
pub struct PartsQuorum<'a> {
    reported: Vec<Vec<Option<ObjectPartInfo>>>,
    part_meta_paths: &'a [String],
    part_numbers: &'a [i32],
    read_quorum: isize,
}

impl PartsQuorum<'_> {
    /// The part as a quorum of the drives reports it, or a part that carries the error.
    fn part_in_quorum(&self, index: usize) -> ObjectPartInfo {
        let (votes, reports) = self.tally(index);
        let winner = Self::most_voted(&votes);
        // A representative report has the maximally occurring ETag.
        if let Some(found) = reports.iter().find(|report| report.e_tag == winner)
            && (votes.get(&winner).copied().unwrap_or(0) as isize) >= self.read_quorum
        {
            return found.clone();
        }
        ObjectPartInfo {
            number: self.part_numbers[index] as usize,
            error: InvalidPart { part_number: self.part_numbers[index], ..Default::default() }.to_string(),
            ..Default::default()
        }
    }

    /// The votes per part ETag or, for a drive that has no usable report, per part meta path
    /// (partMetaQuorumMap collates the errors of failed drives under path/to/part.N), and the usable reports.
    fn tally(&self, index: usize) -> (HashMap<String, i32>, Vec<ObjectPartInfo>) {
        let mut votes: HashMap<String, i32> = HashMap::with_capacity(self.part_numbers.len());
        let mut reports: Vec<ObjectPartInfo> = Vec::new();
        for per_disk in &self.reported {
            let usable = if per_disk.len() == self.part_meta_paths.len() { per_disk[index].as_ref().filter(|report| !report.e_tag.is_empty()) } else { None };
            match usable {
                Some(report) => {
                    reports.push(report.clone());
                    *votes.entry(report.e_tag.clone()).or_insert(0) += 1;
                }
                None => *votes.entry(self.part_meta_paths[index].clone()).or_insert(0) += 1,
            }
        }
        (votes, reports)
    }

    fn most_voted(votes: &HashMap<String, i32>) -> String {
        let mut max_votes: i32 = 0;
        let mut winner = String::new();
        for (key, count) in votes {
            if max_votes < *count {
                max_votes = *count;
                winner = key.clone();
            }
        }
        winner
    }
}

pub fn obj_part_to_part_err(part: &ObjectPartInfo) -> Error {
    if part.error.contains("file not found") {
        return InvalidPart { part_number: part.number as i32, ..Default::default() }.into();
    }
    if part.error.contains("Specified part could not be found") {
        return InvalidPart { part_number: part.number as i32, ..Default::default() }.into();
    }
    if part.error.contains(&anyhow::Error::new(ErasureError::ReadQuorum).to_string()) {
        return anyhow::Error::new(ErasureError::ReadQuorum);
    }
    anyhow!("{}", part.error)
}
