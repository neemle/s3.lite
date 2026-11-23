
#[derive(Clone, Debug, Default)]
pub struct PoolAvailableSpace {
    pub index: usize,
    pub available: u64,    // in bytes
    pub max_used_pct: i32,   // Used disk percentage of most filled disk, rounded down.
}
