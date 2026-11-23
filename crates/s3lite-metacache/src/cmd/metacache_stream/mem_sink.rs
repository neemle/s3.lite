use crate::cmd::metacache_stream::BytesBufferWriter;

// MemSink is the in-memory sink the s2 writer compresses into; drain() forwards it to the output.
pub type MemSink = BytesBufferWriter;
