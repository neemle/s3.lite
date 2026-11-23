use crate::prelude::*;
use crate::*;

// What one pool answers to a read of the info of an object.
pub(super) struct PoolRead {
    pub(super) pool_index: i32,
    pub(super) object_info: ObjectInfo,
    pub(super) err: Option<Error>,
}
