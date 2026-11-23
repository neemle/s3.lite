use crate::prelude::*;
use crate::*;

// The results of a bulk delete, which each group of sets writes for its own objects only.
pub(super) type SharedDeleteResults = parking_lot::Mutex<(Vec<DeletedObject>, Vec<Option<Error>>)>;
