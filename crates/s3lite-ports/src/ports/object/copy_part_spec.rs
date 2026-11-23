use crate::ports::object::CopySpec;

// CopyPartSpec describes a server side copy of a byte range into a part of a multipart upload.
pub struct CopyPartSpec<'a> {
    pub copy: CopySpec<'a>,
    pub upload_id: &'a str,
    pub part_id: i32,
    pub start_offset: i64,
    pub length: i64,
}
