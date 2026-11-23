use crate::*;

// One revision of a version and the drives that hold it.
pub(super) struct Revision {
    pub(super) ver: XlMetaV2ShallowVersion,
    pub(super) meta_v: u8,
    pub(super) count: usize,
}
