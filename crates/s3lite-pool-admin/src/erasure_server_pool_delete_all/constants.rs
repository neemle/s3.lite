use crate::prelude::*;
use crate::erasure_server_pool_delete_all::delete_all_budget_t::DeleteAllBudgetT;

pub static DELETE_ALL_BUDGET: DeleteAllBudgetT = DeleteAllBudgetT { versions: 1000, duration: Duration::from_secs(60) };

// deleteAllRetries bounds how often a version delete that reached its write
// quorum is repeated on the drives that failed it.
pub const DELETE_ALL_RETRIES: usize = 2;
