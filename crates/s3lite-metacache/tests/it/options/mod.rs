//! `listPathOptions`: which entries a listing keeps (prefix, delimiter, marker, deleted, recursion), the cache key paths,
//! `gatherResults` limits and the block index lookups.

mod prefix_gather;
mod block_an;

use prefix_gather::{block_fi, gather, skip};
