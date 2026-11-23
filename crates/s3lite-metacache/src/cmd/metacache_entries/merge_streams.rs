use tokio::sync::mpsc::{Receiver, Sender};
use crate::cmd::metacache_entries::MetaCacheEntry;

// The channels of a merge: the sorted `inputs` are merged into `output` and an entry is kept when `read_quorum` inputs
// carry it.
pub struct MergeStreams<'a> {
    pub inputs: &'a mut Vec<Receiver<MetaCacheEntry>>,
    pub output: Sender<MetaCacheEntry>,
    pub read_quorum: i32,
}
