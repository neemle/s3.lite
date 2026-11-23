use crate::cmd::endpoint::Endpoints;

// PoolEndpoints represent endpoints in a given pool
// along with its setCount and setDriveCount.
#[derive(Clone, Default)]
pub struct PoolEndpoints {
    // indicates if endpoints are provided in non-ellipses style
    pub legacy: bool,
    pub set_count: usize,
    pub drives_per_set: usize,
    pub endpoints: Endpoints,
    pub cmd_line: String,
    pub platform: String,
}
