use crate::prelude::*;
use crate::admin_types;

/// How a heal pass ended before the object was healed.
pub(super) enum HealExit {
    /// Nothing is left to do; the result built so far stands.
    Finished,
    /// The pass failed; the result built so far stands.
    Failed(Error),
    /// The pass failed early; the result describes the drives as they were found.
    Replaced(Box<admin_types::HealResultItem>, Error),
}

impl From<Error> for HealExit {
    fn from(err: Error) -> Self {
        Self::Failed(err)
    }
}
