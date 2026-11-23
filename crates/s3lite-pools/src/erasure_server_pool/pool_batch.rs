use crate::*;

// The objects that every pool deletes by itself, with their positions in the request.
pub(super) struct PoolBatch {
    pub(super) objects: Vec<ObjectToDelete>,
    pub(super) positions: Vec<usize>,
}
