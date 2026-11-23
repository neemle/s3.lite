
// UploadRef addresses a multipart upload of an object.
#[derive(Clone, Copy, Debug)]
pub struct UploadRef<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
    pub upload_id: &'a str,
}

impl<'a> UploadRef<'a> {
pub fn new(bucket: &'a str, object: &'a str, upload_id: &'a str) -> Self {
        UploadRef {
            bucket,
            object,
            upload_id,
        }
    }
}
