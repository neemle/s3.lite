use crate::cmd::metacache_stream::WalkDirWriter;
use crate::cmd::metacache_stream::shared_writer_inner::SharedWriterInner;

// WriterState is where a metacache writer is in its life: its output is only turned into a stream by the first write.
pub(super) enum WriterState {
    // Nothing was written yet (also after a reset): the output the stream goes to.
    Idle(WalkDirWriter),
    Open(SharedWriterInner),
    // Closed (or failed to start); a reset starts a new stream.
    Closed,
}
