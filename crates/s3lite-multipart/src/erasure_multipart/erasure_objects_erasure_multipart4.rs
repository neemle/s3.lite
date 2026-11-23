use crate::prelude::*;
use crate::*;
use s3lite_time::Timestamp;
use crate::erasure_multipart::disk_list::DiskList;
use crate::erasure_multipart::part_rename::PartRename;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart4 {
    // listMultipartUploadsExact preserves the hashed exact-object lookup used by
    // multipart write placement and nonempty public listing prefixes.
    async fn list_multipart_uploads_exact(&self, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo>;
    /// The disks to list uploads from: the local ones, else the non-healing ones.
    async fn disks_for_upload_listing(&self) -> DiskList;
    /// The upload IDs of an object as the first listable disk holds them; none when the object has no uploads.
    async fn list_upload_ids(&self, bucket: &str, object: &str) -> Result<Option<(Arc<dyn StorageAPI>, Vec<String>)>>;
    async fn upload_infos(&self, disk: &Arc<dyn StorageAPI>, bucket: &str, object: &str, upload_ids: Vec<String>) -> Result<Vec<MultipartInfo>>;
    async fn list_multipart_uploads(&self, args: ListUploadsArgs<'_>) -> Result<ListMultipartsInfo>;
    // newMultipartUpload - wrapper for initializing a new multipart
    // request; returns a unique upload id.
    //
    // Internally this function creates 'uploads.json' associated for the
    // incoming object at
    // '.minio.sys/multipart/bucket/object/uploads.json' on all the
    // disks. `uploads.json` carries metadata regarding on-going multipart
    // operation(s) on the object.
    async fn perform_new_multipart_upload(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult>;
    async fn start_upload(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<NewMultipartUploadResult>;
    /// A new upload ID, and the directory of the upload.
    fn new_upload_id(&self, bucket: &str, object: &str, mod_time: Timestamp) -> (String, String);
    /// Fails an upload or a completion whose precondition does not hold.
    async fn check_write_precondition(&self, bucket: &str, object: &str, options: &ObjectOptions) -> Result<()>;
    /// The data and parity drive counts of a new upload, based on the storage class metadata. When the storage class is
    /// availability optimized, the parity is raised by the number of offline drives.
    fn upload_drive_counts(&self, bucket: &str, object: &str, online_disks: &[Option<Arc<dyn StorageAPI>>], user_defined: &mut HashMap<String, String>) -> Result<(i32, i32)>;
    // NewMultipartUpload - initialize a new multipart upload, returns a
    // unique id. The unique id returned here is of UUID form, for each
    // subsequent request each UUID is unique.
    //
    // Implements S3 compatible initiate multipart API.
    async fn new_multipart_upload(&self, bucket: &str, object: &str, options: ObjectOptions) -> Result<NewMultipartUploadResult>;
    async fn rename_part_on_disk(disk: Option<Arc<dyn StorageAPI>>, mv: RenameMove, opts_meta: Vec<u8>, skip_parent: String) -> Result<()>;
    // renamePart - renames multipart part to its relevant location under uploadID.
    async fn rename_part(&self, disks: &[Option<Arc<dyn StorageAPI>>], rename: &PartRename<'_>) -> (DiskList, Result<()>);
}
