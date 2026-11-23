use crate::chain::{CloseGuard, IndexFn};
use s3lite_services::internal::hash;

/// What the compressor stage adds to the options.
pub(crate) struct Compression {
    pub index: Option<IndexFn>,
    pub checksum: Option<hash::Checksum>,
    pub guard: CloseGuard,
}

impl Compression {
pub(crate) fn none() -> Compression {
        Compression { index: None, checksum: None, guard: CloseGuard(None) }
    }
}
