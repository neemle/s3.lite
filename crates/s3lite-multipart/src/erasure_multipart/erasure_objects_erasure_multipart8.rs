use crate::prelude::*;
use crate::*;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as RawURLEncoding;

/// Methods of `ErasureObjects` that live in this crate (an extension of the type of a lower crate).
#[allow(async_fn_in_trait)]
pub trait ErasureObjectsErasureMultipart8 {
    // abortMultipartUpload retains read-quorum validation and best-effort cleanup.
    // It does not fence creation writes still executing after a storage timeout.
    async fn perform_abort_multipart_upload(&self, bucket: &str, object: &str, upload_id: &str, options: ObjectOptions) -> Result<bool>;
    /// An upload ID decodes to a text with an internal ID that is a plain name.
    fn check_upload_id_format(bucket: &str, object: &str, upload_id: &str) -> Result<()>;
    // AbortMultipartUpload cancels an upload using read-quorum validation.
    // Offline part data may still need stale-upload cleanup after its drives return.
    async fn abort_multipart_upload(&self, bucket: &str, object: &str, upload_id: &str, options: ObjectOptions) -> Result<()>;
}

impl ErasureObjectsErasureMultipart8 for ErasureObjects {

    // abortMultipartUpload retains read-quorum validation and best-effort cleanup.
    // It does not fence creation writes still executing after a storage timeout.
    async fn perform_abort_multipart_upload(&self, bucket: &str, object: &str, upload_id: &str, options: ObjectOptions) -> Result<bool> {
        if !options.no_audit_log {
            audit_object_erasure_set(&GLOBAL_CONTEXT, "AbortMultipartUpload", object, self);
        }
        Self::check_upload_id_format(bucket, object, upload_id)?;
        // defer er.deleteAll(...) is emulated at the end
        let found = match self.check_upload_id_exists(bucket, object, upload_id, false).await {
            Ok(_) => Ok(true),
            Err(error) => {
                let error = to_object_err(error, &[bucket, object, upload_id]);
                if s3lite_errkit::find::<_, InvalidUploadID>(&error).is_some() { Ok(false) } else { Err(error) }
            }
        };
        self.delete_all(self.sys().multipart(), &self.get_upload_id_dir(bucket, object, upload_id)).await;
        found
    }

    /// An upload ID decodes to a text with an internal ID that is a plain name.
    fn check_upload_id_format(bucket: &str, object: &str, upload_id: &str) -> Result<()> {
        let Ok(decoded) = RawURLEncoding.decode(upload_id) else {
            return Err(MalformedUploadID { upload_id: upload_id.to_string() }.into());
        };
        let decoded = String::from_utf8_lossy(&decoded);
        let internal_id = decoded.split_once('.').map_or("", |(_, id)| id);
        if internal_id.is_empty() | (internal_id == ".") | (internal_id == "..") | internal_id.contains(['/', '\\']) {
            return Err(InvalidUploadID { bucket: bucket.to_string(), object: object.to_string(), upload_id: upload_id.to_string() }.into());
        }
        Ok(())
    }

    // AbortMultipartUpload cancels an upload using read-quorum validation.
    // Offline part data may still need stale-upload cleanup after its drives return.
    async fn abort_multipart_upload(&self, bucket: &str, object: &str, upload_id: &str, options: ObjectOptions) -> Result<()> {
        let found = self.perform_abort_multipart_upload(bucket, object, upload_id, options).await?;
        if !found {
            return Err(InvalidUploadID { bucket: bucket.to_string(), object: object.to_string(), upload_id: upload_id.to_string() }.into());
        }
        Ok(())
    }
}
