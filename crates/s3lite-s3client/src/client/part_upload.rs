use crate::client::upload_ref::UploadRef;

/// One part `Core.PutObjectPart` uploads: the upload it belongs to, its number, the reader and the size (`-1`: unknown, buffered).
pub struct PartUpload<'a, R> {
    pub upload: UploadRef<'a>,
    pub part_id: i32,
    pub reader: R,
    pub size: i64,
}

impl<'a, R> PartUpload<'a, R> {
pub fn new(upload: UploadRef<'a>, part_id: i32, reader: R, size: i64) -> PartUpload<'a, R> {
        PartUpload { upload, part_id, reader, size }
    }
}
