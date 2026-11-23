use crate::metacache_set::finished::Finished;

// A step of the stream either goes around the loop again (after waiting, when it has to retry) or finishes it.
pub(super) type Step = std::result::Result<(), Finished>;
