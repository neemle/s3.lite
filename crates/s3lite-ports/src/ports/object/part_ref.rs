use crate::ports::object::UploadRef;

// PartRef addresses one part of a multipart upload.
#[derive(Clone, Copy, Debug)]
pub struct PartRef<'a> {
    pub upload: UploadRef<'a>,
    pub part_id: i32,
}
