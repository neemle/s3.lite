use std::collections::{BTreeMap, HashMap};

/// The state of the fake cluster.
#[derive(Default)]
pub(super) struct Cluster {
    /// key -> (value, lease)
    pub(super) keys: BTreeMap<Vec<u8>, (Vec<u8>, i64)>,
    /// lease -> ttl in seconds
    pub(super) leases: BTreeMap<i64, i64>,
    pub(super) next_lease: i64,
    /// lock name -> the lease that holds it
    pub(super) locks: HashMap<Vec<u8>, i64>,
    /// grant answers with an error text instead of an id
    pub(super) grant_error: Option<String>,
    /// the watch answers with a canceled response
    pub(super) cancel_watches: bool,
    /// the watch is confirmed and then ends
    pub(super) end_watches: bool,
    /// the status call never answers
    pub(super) hang_status: bool,
    /// range calls never answer
    pub(super) hang_range: bool,
}
