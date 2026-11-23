use crate::*;

// MovedVersions names the versions of one object that a data movement walk saw in its source pool.
#[derive(Clone, Copy)]
pub struct MovedVersions<'a> {
    pub object: ObjectRef<'a>,
    pub source: usize,
    pub versions: &'a [FileInfo],
}
