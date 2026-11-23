use s3lite_types::cmd::ObjectInfo;

/// The part of a stored object whose blocks are decrypted.
pub struct BlocksRequest<'a> {
    pub seq_number: u32,
    pub part_start: usize,
    pub object_info: &'a ObjectInfo,
    pub copy_source: bool,
}
