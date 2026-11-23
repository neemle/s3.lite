use std::fmt::Write as _;

/// MAX_DEPTH - the nesting limit of the scanner. Go allows 10000 levels; the decoded tree here is walked and dropped
/// recursively, which at 5000 levels overflows the 2 MiB stack of a request worker (found by tests/it/panics.rs), so
/// the limit is 1000: no policy document or condition value legitimately nests deeper than a handful of levels.
pub(super) const MAX_DEPTH: usize = 1000;
