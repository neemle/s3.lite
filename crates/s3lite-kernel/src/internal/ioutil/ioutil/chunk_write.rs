
/// What `writeChunk` managed to write and the write error that stopped it, if any.
pub(super) struct ChunkWrite {
    pub(super) nw: i64,
    pub(super) err: Option<std::io::Error>,
}
