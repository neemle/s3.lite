use crate::client::upload_ref::UploadRef;

/// One part of a multipart upload that is read from a reader: which part and how many bytes.
pub(super) struct PartSlice<'a> {
    pub(super) up: UploadRef<'a>,
    pub(super) part_number: i32,
    pub(super) len: i64,
}
