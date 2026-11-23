use crate::prelude::*;
use crate::*;

// The objects of a batch that one pool deletes in one pass.
#[derive(Default)]
pub(super) struct PoolBatch {
    pub(super) objects: Vec<ObjectToDelete>,
    pub(super) indices: Vec<usize>,
    pub(super) deleted: Vec<DeletedObject>,
    pub(super) errs: Vec<Option<Error>>,
}
