//! Cache lifecycle: status transitions of one cache entry, retention rules, the per-bucket index (find, update, cleanup,
//! delete), the process manager (buckets, trash) and the remote state check. Disk deletes go through the fake env.

mod cache_an;
mod cache_bucket;
mod local_out;

use cache_an::{ago, deleted_for, started};
use cache_bucket::{peer_state_case};
