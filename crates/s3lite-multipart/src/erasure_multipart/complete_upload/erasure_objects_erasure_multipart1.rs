use crate::prelude::*;
use crate::*;
use crate::erasure_multipart::complete_upload::complete_upload::CompleteUpload;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart1 {
    // CompleteMultipartUpload - completes an ongoing multipart
    // transaction after receiving all the parts indicated by the client.
    // Returns an md5sum calculated by concatenating all the individual
    // md5sums of all the parts.
    //
    // Implements S3 compatible Complete multipart API.
    async fn complete_multipart_upload(&self, upload: UploadRef<'_>, parts: &[CompletePart], options: ObjectOptions) -> Result<ObjectInfo>;
}

impl ErasureObjectsErasureMultipart1 for ErasureObjects {
    // CompleteMultipartUpload - completes an ongoing multipart
    // transaction after receiving all the parts indicated by the client.
    // Returns an md5sum calculated by concatenating all the individual
    // md5sums of all the parts.
    //
    // Implements S3 compatible Complete multipart API.
    async fn complete_multipart_upload(&self, upload: UploadRef<'_>, parts: &[CompletePart], options: ObjectOptions) -> Result<ObjectInfo> {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "CompleteMultipartUpload", upload.object, self);
        }
        CompleteUpload { set: self, upload, parts, options }.run().await
    }
}
