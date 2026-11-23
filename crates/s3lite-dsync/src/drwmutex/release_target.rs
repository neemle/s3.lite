
/// How granted locks are released: for whom, read or write lock, which resources, and how many lockers may keep their
/// entry (`tolerance`) for the release to still count as successful.
#[derive(Debug, Clone)]
pub struct ReleaseTarget {
    pub owner: String,
    pub is_read_lock: bool,
    pub names: Vec<String>,
    pub tolerance: isize,
}
