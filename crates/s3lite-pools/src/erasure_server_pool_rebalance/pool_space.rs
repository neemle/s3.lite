
// The capacity and the free space of a pool.
#[derive(Clone, Default)]
pub struct PoolSpace {
    pub available_space: u64,
    pub total_space: u64,
}
