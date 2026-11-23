use crate::prelude::*;
use crate::*;

/// An upload directory to read, with the drive that listed it.
pub struct ScanCandidate {
    pub(super) path: String,
    pub(super) source: Arc<dyn StorageAPI>,
}
