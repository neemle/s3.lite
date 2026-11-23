use crate::cmd::metacache_entries::MetaCacheEntriesSorted;
use crate::prelude::Error;

// GatheredResults is what `listPathOptions::gatherResults` hands out: the entries and the error that ended it.
pub(super) type GatheredResults = (MetaCacheEntriesSorted, Option<Error>);
