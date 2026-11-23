use crate::*;

// The objects of a bulk delete that go to the pools as data deletes, with their positions in the request and the
// Object Lock state with which their ILM expiry was approved.
#[derive(Default)]
pub(super) struct DataDeletes {
    pub(super) objects: Vec<ObjectToDelete>,
    pub(super) positions: Vec<usize>,
    pub(super) approved: Vec<ObjectLockState>,
}
