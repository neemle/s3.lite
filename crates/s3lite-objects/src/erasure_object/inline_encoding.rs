
// The shards of an object that is small enough to travel inside xl.meta.
pub(super) struct InlineEncoding {
    pub(super) size: i64,
    // Per disk, None for a disk that could not complete the encode.
    pub(super) shards: Vec<Option<Vec<u8>>>,
}
