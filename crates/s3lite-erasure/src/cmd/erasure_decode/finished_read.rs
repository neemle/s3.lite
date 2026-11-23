use crate::cmd::erasure_decode::read_outcome::ReadOutcome;

// One finished read: the reader, its buffer and what came of the read.
pub(super) struct FinishedRead {
    pub(super) index: usize,
    pub(super) buf_idx: usize,
    pub(super) buffer: Vec<u8>,
    pub(super) outcome: ReadOutcome,
}
