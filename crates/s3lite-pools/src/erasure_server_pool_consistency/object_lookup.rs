use crate::prelude::*;

// What the pools hold for one object of a batch.
pub(super) struct ObjectLookup {
    // The pool that wins reads, none when no pool holds the object.
    pub(super) primary: Option<usize>,
    pub(super) tiered: bool,
    pub(super) err: Option<Error>,
}
