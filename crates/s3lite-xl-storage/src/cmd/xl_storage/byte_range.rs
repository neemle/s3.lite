
/// ByteRange is the window of a file read as a stream: `length` bytes from `offset` (negative length reads to the end).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ByteRange {
    pub offset: i64,
    pub length: i64,
}
