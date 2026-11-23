use crate::*;

// deleteAllCopy is the copy of a version in a pool: the revision of it that
// the authoritative history of the set of the key in that pool accepted.
// Copies of one write share its ModTime, since data movement keeps it and
// writes a new data dir. Other writes of a version ID, such as null versions
// written in several pools, have another ModTime.
#[derive(Clone)]
pub struct DeleteAllCopy {
    pub pool: usize,
    pub fi: FileInfo,
}
