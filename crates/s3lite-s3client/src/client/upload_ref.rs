use crate::client::object_ref::ObjectRef;

/// A multipart upload: the object it builds and its upload id.
#[derive(Debug, Clone, Copy)]
pub struct UploadRef<'a> {
    pub dest: ObjectRef<'a>,
    pub upload_id: &'a str,
}

impl<'a> UploadRef<'a> {
pub fn new(bucket_name: &'a str, object_name: &'a str, upload_id: &'a str) -> UploadRef<'a> {
        UploadRef { dest: ObjectRef::new(bucket_name, object_name), upload_id }
    }
}
